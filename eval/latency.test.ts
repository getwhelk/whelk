import { afterAll, beforeAll, describe, expect, test } from "bun:test";

import {
  LOOP_TOOLS,
  formatSummary,
  measureStream,
  median,
  runToolLoop,
  streamComplete,
  summarize,
  type RunMeasure,
  type StreamMeasure,
} from "./latency";

function stepClock(step = 10) {
  let t = 0;
  return () => (t += step);
}

async function fixtureStream(
  name: string,
): Promise<ReadableStream<Uint8Array>> {
  const text = await Bun.file(
    `${import.meta.dir}/fixtures/latency/${name}`,
  ).text();
  const frames = text.split("\n\n").filter((f) => f.trim().length > 0);
  const encoder = new TextEncoder();
  return new ReadableStream({
    start(controller) {
      for (const frame of frames)
        controller.enqueue(encoder.encode(`${frame}\n\n`));
      controller.close();
    },
  });
}

describe("measureStream on a fixture stream", () => {
  test("a chat stream gives time to first token, usage tokens and the rate", async () => {
    const m = await measureStream(
      await fixtureStream("chat.sse"),
      0,
      stepClock(),
    );
    expect(m.ttftMs).toBe(20);
    expect(m.wallMs).toBe(90);
    expect(m.completionTokens).toBe(5);
    expect(m.tokenSource).toBe("usage");
    expect(m.tokensPerSecond).toBeCloseTo(4000 / 70, 5);
    expect(m.promptTokens).toBe(40);
    expect(m.cachedTokens).toBe(32);
    expect(m.content).toBe("Weights stay in memory.");
    expect(m.toolCalls).toEqual([]);
  });

  test("a tool-call stream assembles the call and counts deltas without usage", async () => {
    const m = await measureStream(
      await fixtureStream("tool.sse"),
      0,
      stepClock(),
    );
    expect(m.ttftMs).toBe(20);
    expect(m.wallMs).toBe(70);
    expect(m.completionTokens).toBe(3);
    expect(m.tokenSource).toBe("deltas");
    expect(m.tokensPerSecond).toBeCloseTo(2000 / 50, 5);
    expect(m.cachedTokens).toBe(120);
    expect(m.toolCalls).toEqual([
      {
        id: "call_1",
        type: "function",
        function: { name: "read_file", arguments: '{"path":"Cargo.toml"}' },
      },
    ]);
  });

  test("a frame split across two reads is joined before it is parsed", async () => {
    const encoder = new TextEncoder();
    const parts = [
      'data: {"choices":[{"delta":{"content":"he',
      'llo"}}]}\n\ndata: [DONE]\n\n',
    ];
    const stream = new ReadableStream<Uint8Array>({
      start(controller) {
        for (const p of parts) controller.enqueue(encoder.encode(p));
        controller.close();
      },
    });
    const m = await measureStream(stream, 0, stepClock());
    expect(m.content).toBe("hello");
    expect(m.ttftMs).toBe(20);
    expect(m.tokensPerSecond).toBeNull();
  });

  test("a thinking stream counts its reasoning, and usage wins when it names it", async () => {
    const thinking = (usage: object | null) =>
      new ReadableStream<Uint8Array>({
        start(controller) {
          const frames = [
            { choices: [{ delta: { reasoning_content: "I should " } }] },
            { choices: [{ delta: { reasoning_content: "read it." } }] },
            { choices: [{ delta: { content: "Done." } }] },
            ...(usage ? [{ choices: [], usage }] : []),
          ];
          for (const f of frames)
            controller.enqueue(
              new TextEncoder().encode(`data: ${JSON.stringify(f)}\n\n`),
            );
          controller.enqueue(new TextEncoder().encode("data: [DONE]\n\n"));
          controller.close();
        },
      });
    const counted = await measureStream(thinking(null), 0, stepClock());
    expect(counted.reasoningTokens).toBe(2);
    expect(counted.completionTokens).toBe(3);
    expect(counted.prefillMs).toBe(10);
    expect(counted.decodeMs).toBe(40);
    const reported = await measureStream(
      thinking({
        completion_tokens: 40,
        completion_tokens_details: { reasoning_tokens: 30 },
      }),
      0,
      stepClock(),
    );
    expect(reported.reasoningTokens).toBe(30);
  });

  test("a stream with no output has no time to first token", async () => {
    const stream = new ReadableStream<Uint8Array>({
      start(controller) {
        controller.enqueue(new TextEncoder().encode("data: [DONE]\n\n"));
        controller.close();
      },
    });
    const m = await measureStream(stream, 0, stepClock());
    expect(m.ttftMs).toBeNull();
    expect(m.completionTokens).toBe(0);
  });
});

const seenBodies: Record<string, unknown>[] = [];
let script: string[] = [];
let failWith: number | null = null;
let server: ReturnType<typeof Bun.serve>;
let base: string;

function sse(chunks: object[]): string {
  return [
    ...chunks.map((c) => `data: ${JSON.stringify(c)}\n\n`),
    "data: [DONE]\n\n",
  ].join("");
}

const TOOL_TURN = sse([
  {
    choices: [
      {
        delta: {
          tool_calls: [
            {
              index: 0,
              id: "c1",
              function: {
                name: "read_file",
                arguments: '{"path":"Cargo.toml"}',
              },
            },
          ],
        },
      },
    ],
  },
]);

const FINAL_TURN = sse([
  { choices: [{ delta: { content: "tidepool " } }] },
  { choices: [{ delta: { content: "0.3.1" } }] },
]);

beforeAll(() => {
  server = Bun.serve({
    port: 0,
    async fetch(request) {
      seenBodies.push((await request.json()) as Record<string, unknown>);
      if (failWith !== null)
        return new Response("no such model", { status: failWith });
      return new Response(script.shift() ?? FINAL_TURN, {
        headers: { "content-type": "text/event-stream" },
      });
    },
  });
  base = `http://127.0.0.1:${server.port}`;
});

afterAll(() => server.stop(true));

describe("the request and the tool loop against a scripted endpoint", () => {
  test("a streamed request asks for usage and bounds the output", async () => {
    seenBodies.length = 0;
    script = [FINAL_TURN];
    const m = await streamComplete(base, "m", { maxTokens: 64 })([
      { role: "user", content: "hi" },
    ]);
    expect(m.content).toBe("tidepool 0.3.1");
    expect(seenBodies[0]).toMatchObject({
      model: "m",
      stream: true,
      stream_options: { include_usage: true },
      temperature: 0,
      max_tokens: 64,
    });
  });

  test("the loop runs a tool, sends its result, and stops on a final answer", async () => {
    seenBodies.length = 0;
    script = [TOOL_TURN, FINAL_TURN];
    const loop = await runToolLoop(streamComplete(base, "m"));
    expect(loop.finished).toBe(true);
    expect(loop.requests.length).toBe(2);
    expect(loop.wallMs).toBeGreaterThanOrEqual(0);
    const second = seenBodies[1].messages as {
      role: string;
      content: string | null;
    }[];
    expect(second.at(-1)).toMatchObject({
      role: "tool",
      content: '[package]\nname = "tidepool"\nversion = "0.3.1"',
    });
    expect((seenBodies[1].tools as unknown[]).length).toBe(LOOP_TOOLS.length);
  });

  test("with tool-round thinking off, only the rounds after a tool result ask for no thinking", async () => {
    seenBodies.length = 0;
    script = [TOOL_TURN, FINAL_TURN];
    const loop = await runToolLoop(
      streamComplete(base, "m"),
      4,
      undefined,
      false,
    );
    expect(loop.toolMs.length).toBe(2);
    expect(seenBodies[0].chat_template_kwargs).toBeUndefined();
    expect(seenBodies[1].chat_template_kwargs).toEqual({
      enable_thinking: false,
    });
  });

  test("the loop stops at the iteration cap and says so", async () => {
    script = [TOOL_TURN, TOOL_TURN];
    const loop = await runToolLoop(streamComplete(base, "m"), 2);
    expect(loop.finished).toBe(false);
    expect(loop.requests.length).toBe(2);
  });

  test("a refused request names the address and what to check", async () => {
    failWith = 404;
    try {
      await expect(
        streamComplete(base, "missing")([{ role: "user", content: "hi" }]),
      ).rejects.toThrow(
        /answered 404.*Check the base address and the model id/,
      );
    } finally {
      failWith = null;
    }
  });
});

function measure(
  ttftMs: number | null,
  tokensPerSecond: number | null,
  reasoningTokens = 0,
): StreamMeasure {
  return {
    ttftMs,
    wallMs: (ttftMs ?? 0) + 100,
    completionTokens: 10,
    reasoningTokens,
    tokenSource: "usage",
    prefillMs: ttftMs,
    decodeMs: 100,
    tokensPerSecond,
    promptTokens: null,
    cachedTokens: null,
    content: "",
    toolCalls: [],
  };
}

describe("the summary", () => {
  test("median ignores a missing value and averages an even count", () => {
    expect(median([3, null, 1, 2])).toBe(2);
    expect(median([4, 1, 3, 2])).toBe(2.5);
    expect(median([null])).toBeNull();
  });

  test("later loop requests are summarized apart from the first", () => {
    const runs: RunMeasure[] = [
      {
        chat: measure(500, 20),
        loop: {
          requests: [measure(900, 15), measure(100, 15)],
          toolMs: [5, 0],
          wallMs: 2000,
          finished: true,
        },
      },
      {
        chat: measure(300, 30),
        loop: {
          requests: [measure(700, 15), measure(80, 15), measure(60, 15)],
          toolMs: [5, 5, 5],
          wallMs: 1500,
          finished: false,
        },
      },
    ];
    const s = summarize(runs);
    expect(s.chatTtftMs).toBe(400);
    expect(s.chatTokensPerSecond).toBe(25);
    expect(s.loopFirstTtftMs).toBe(800);
    expect(s.loopLaterTtftMs).toBe(80);
    expect(s.loopsFinished).toBe(1);
    expect(formatSummary("m", s)).toContain("| tool loops finished | 1 of 2 |");
  });

  test("thinking goes off for tool rounds only when reasoning is over half their output", () => {
    const tool = (reasoning: number) => ({
      ...measure(100, 10, reasoning),
      toolCalls: [
        {
          id: "c",
          type: "function" as const,
          function: { name: "grep", arguments: "{}" },
        },
      ],
    });
    const run = (requests: StreamMeasure[]): RunMeasure => ({
      chat: measure(100, 10),
      loop: {
        requests,
        toolMs: requests.map(() => 0),
        wallMs: 1,
        finished: true,
      },
    });
    const heavy = summarize([run([tool(8), tool(6), measure(100, 10, 9)])]);
    expect(heavy.toolRoundReasoningShare).toBe(0.7);
    expect(heavy.thinkingOffForToolRounds).toBe(true);
    expect(formatSummary("m", heavy)).toContain(
      "| turn thinking off for tool rounds | yes |",
    );
    const light = summarize([run([tool(2), tool(3)])]);
    expect(light.thinkingOffForToolRounds).toBe(false);
    expect(
      summarize([run([measure(100, 10)])]).thinkingOffForToolRounds,
    ).toBeNull();
  });
});
