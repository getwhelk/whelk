export interface ChatMessage {
  role: "system" | "user" | "assistant" | "tool";
  content: string | null;
  tool_calls?: ToolCall[];
  tool_call_id?: string;
  name?: string;
}

export interface ToolCall {
  id: string;
  type: "function";
  function: { name: string; arguments: string };
}

export interface ToolDef {
  name: string;
  description: string;
  parameters: Record<string, unknown>;
}

// The chat route for an OpenAI-compatible base: with or without a trailing
// `/v1`, the route is `<base>/v1/chat/completions`.
function chatCompletionsURL(baseURL: string): string {
  const trimmed = baseURL.replace(/\/+$/, "");
  const base = trimmed.endsWith("/v1") ? trimmed : `${trimmed}/v1`;
  return `${base}/chat/completions`;
}

// Split an SSE buffer into whole frames, each the `data:` lines of one event,
// and return the unfinished tail.
function sseFrames(buffer: string): { frames: string[]; rest: string } {
  const parts = buffer.split(/\r?\n\r?\n/);
  const rest = parts.pop() ?? "";
  const frames = parts
    .map((part) =>
      part
        .split(/\r?\n/)
        .filter((line) => line.startsWith("data:"))
        .map((line) => line.slice(5).trimStart())
        .join("\n"),
    )
    .filter((data) => data.length > 0);
  return { frames, rest };
}

export type Clock = () => number;

export interface StreamMeasure {
  ttftMs: number | null;
  wallMs: number;
  completionTokens: number;
  reasoningTokens: number;
  tokenSource: "usage" | "deltas";
  prefillMs: number | null;
  decodeMs: number;
  tokensPerSecond: number | null;
  promptTokens: number | null;
  cachedTokens: number | null;
  content: string;
  toolCalls: ToolCall[];
}

export interface LoopMeasure {
  requests: StreamMeasure[];
  toolMs: number[];
  wallMs: number;
  finished: boolean;
}

export interface RunMeasure {
  chat: StreamMeasure;
  loop: LoopMeasure;
}

export type StreamComplete = (
  messages: ChatMessage[],
  tools?: ToolDef[],
  thinking?: boolean,
) => Promise<StreamMeasure>;

interface Delta {
  content?: string | null;
  reasoning_content?: string | null;
  reasoning?: string | null;
  tool_calls?: {
    index?: number;
    id?: string;
    function?: { name?: string; arguments?: string };
  }[];
}

interface Chunk {
  choices?: { delta?: Delta }[];
  usage?: {
    completion_tokens?: number;
    completion_tokens_details?: { reasoning_tokens?: number };
    prompt_tokens?: number;
    prompt_tokens_details?: { cached_tokens?: number };
  } | null;
  timings?: { cache_n?: number };
}

function hasOutput(delta: Delta): boolean {
  return Boolean(
    delta.content ||
    delta.reasoning_content ||
    delta.reasoning ||
    delta.tool_calls?.length,
  );
}

function mergeToolCalls(calls: ToolCall[], delta: Delta): void {
  for (const part of delta.tool_calls ?? []) {
    const index = part.index ?? calls.length;
    const call = (calls[index] ??= {
      id: "",
      type: "function",
      function: { name: "", arguments: "" },
    });
    if (part.id) call.id = part.id;
    if (part.function?.name) call.function.name += part.function.name;
    if (part.function?.arguments)
      call.function.arguments += part.function.arguments;
  }
}

export async function measureStream(
  body: ReadableStream<Uint8Array>,
  started: number,
  now: Clock,
): Promise<StreamMeasure> {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  const toolCalls: ToolCall[] = [];
  let buffer = "";
  let content = "";
  let firstAt: number | null = null;
  let deltas = 0;
  let reasoningDeltas = 0;
  let usage: Chunk["usage"] = null;
  let cacheN: number | null = null;
  let done = false;

  while (!done) {
    const read = await reader.read();
    if (read.done) break;
    const at = now();
    buffer += decoder.decode(read.value, { stream: true });
    const { frames, rest } = sseFrames(buffer);
    buffer = rest;
    for (const frame of frames) {
      if (frame === "[DONE]") {
        done = true;
        break;
      }
      const chunk = JSON.parse(frame) as Chunk;
      if (chunk.usage) usage = chunk.usage;
      if (chunk.timings?.cache_n !== undefined) cacheN = chunk.timings.cache_n;
      const delta = chunk.choices?.[0]?.delta;
      if (!delta || !hasOutput(delta)) continue;
      firstAt ??= at;
      deltas += 1;
      if (delta.reasoning_content || delta.reasoning) reasoningDeltas += 1;
      content += delta.content ?? "";
      mergeToolCalls(toolCalls, delta);
    }
  }
  await reader.cancel().catch(() => undefined);

  const ended = now();
  const fromUsage = usage?.completion_tokens;
  const completionTokens = fromUsage ?? deltas;
  const decodeMs = firstAt === null ? 0 : ended - firstAt;
  return {
    ttftMs: firstAt === null ? null : firstAt - started,
    wallMs: ended - started,
    completionTokens,
    reasoningTokens:
      usage?.completion_tokens_details?.reasoning_tokens ?? reasoningDeltas,
    tokenSource: fromUsage === undefined ? "deltas" : "usage",
    prefillMs: firstAt === null ? null : firstAt - started,
    decodeMs,
    tokensPerSecond:
      decodeMs > 0 && completionTokens > 1
        ? ((completionTokens - 1) * 1000) / decodeMs
        : null,
    promptTokens: usage?.prompt_tokens ?? null,
    cachedTokens: usage?.prompt_tokens_details?.cached_tokens ?? cacheN,
    content,
    toolCalls: toolCalls.filter(Boolean),
  };
}

export function streamComplete(
  baseURL: string,
  model: string,
  options: { apiKey?: string; maxTokens?: number; now?: Clock } = {},
): StreamComplete {
  const url = chatCompletionsURL(baseURL);
  const now = options.now ?? (() => performance.now());
  return async (messages, tools, thinking = true) => {
    const body: Record<string, unknown> = {
      model,
      messages,
      stream: true,
      stream_options: { include_usage: true },
      temperature: 0,
      max_tokens: options.maxTokens ?? 256,
    };
    if (tools?.length) {
      body.tools = tools.map((t) => ({ type: "function", function: t }));
      body.tool_choice = "auto";
    }
    if (!thinking) body.chat_template_kwargs = { enable_thinking: false };
    const started = now();
    const res = await fetch(url, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        ...(options.apiKey
          ? { authorization: `Bearer ${options.apiKey}` }
          : {}),
      },
      body: JSON.stringify(body),
    });
    if (!res.ok || !res.body) {
      const text = (await res.text()).slice(0, 200);
      throw new Error(
        `${model}: ${url} answered ${res.status} ${res.statusText}. Check the base address and the model id. ${text}`,
      );
    }
    return measureStream(res.body, started, now);
  };
}

export const CHAT_MESSAGES: ChatMessage[] = [
  { role: "system", content: "You are a concise assistant." },
  {
    role: "user",
    content:
      "In three sentences, explain why a server keeps a model's weights in memory between requests.",
  },
];

export const LOOP_SYSTEM = [
  "You are a coding agent in a Work session. You act on a repository through tools.",
  "Read before you write. Call one tool at a time unless the calls are independent.",
  "When a tool returns an error, read the error and correct the call.",
  "When you have the answer, reply in one short paragraph and call no tool.",
  "Never invent a file. Report what the tools returned.",
].join("\n");

export const LOOP_TOOLS: ToolDef[] = [
  {
    name: "list_dir",
    description: "List the entries of a directory in the workspace.",
    parameters: {
      type: "object",
      properties: { path: { type: "string", description: "A directory." } },
      required: ["path"],
    },
  },
  {
    name: "read_file",
    description: "Read a text file in the workspace.",
    parameters: {
      type: "object",
      properties: { path: { type: "string", description: "A file path." } },
      required: ["path"],
    },
  },
  {
    name: "grep",
    description: "Search the workspace for a regular expression.",
    parameters: {
      type: "object",
      properties: {
        pattern: { type: "string" },
        path: { type: "string" },
      },
      required: ["pattern"],
    },
  },
];

const LOOP_FILES: Record<string, string> = {
  ".": "README.md\nsrc/\nCargo.toml",
  "README.md":
    "# tidepool\n\nA small library that folds an event log into a view.",
  "Cargo.toml": '[package]\nname = "tidepool"\nversion = "0.3.1"',
};

export function loopTool(call: ToolCall): string {
  let args: Record<string, unknown> = {};
  try {
    args = JSON.parse(call.function.arguments || "{}");
  } catch {
    return "ERROR: the arguments are not JSON. Send a JSON object.";
  }
  const path = String(args.path ?? ".").replace(/^\.\//, "") || ".";
  if (call.function.name === "grep") return 'Cargo.toml:2:name = "tidepool"';
  return LOOP_FILES[path] ?? `ERROR: no such path ${path}`;
}

export const LOOP_MESSAGES: ChatMessage[] = [
  { role: "system", content: LOOP_SYSTEM },
  {
    role: "user",
    content:
      "What is the package name and version in this repository? Use the tools.",
  },
];

export async function runToolLoop(
  complete: StreamComplete,
  maxIterations = 4,
  now: Clock = () => performance.now(),
  toolRoundThinking = true,
): Promise<LoopMeasure> {
  const messages: ChatMessage[] = [...LOOP_MESSAGES];
  const requests: StreamMeasure[] = [];
  const toolMs: number[] = [];
  const started = now();
  for (let i = 0; i < maxIterations; i++) {
    const turn = await complete(
      messages,
      LOOP_TOOLS,
      i === 0 || toolRoundThinking,
    );
    requests.push(turn);
    if (turn.toolCalls.length === 0) {
      toolMs.push(0);
      return { requests, toolMs, wallMs: now() - started, finished: true };
    }
    messages.push({
      role: "assistant",
      content: turn.content || null,
      tool_calls: turn.toolCalls,
    });
    const toolStarted = now();
    for (const call of turn.toolCalls) {
      messages.push({
        role: "tool",
        tool_call_id: call.id,
        name: call.function.name,
        content: loopTool(call),
      });
    }
    toolMs.push(now() - toolStarted);
  }
  return { requests, toolMs, wallMs: now() - started, finished: false };
}

export function median(values: (number | null)[]): number | null {
  const present = values
    .filter((v): v is number => v !== null)
    .sort((a, b) => a - b);
  if (present.length === 0) return null;
  const mid = Math.floor(present.length / 2);
  return present.length % 2
    ? present[mid]
    : (present[mid - 1] + present[mid]) / 2;
}

export interface Summary {
  runs: number;
  chatTtftMs: number | null;
  chatTokensPerSecond: number | null;
  chatWallMs: number | null;
  loopFirstTtftMs: number | null;
  loopLaterTtftMs: number | null;
  loopRequests: number | null;
  loopWallMs: number | null;
  loopsFinished: number;
  toolRoundReasoningShare: number | null;
  thinkingOffForToolRounds: boolean | null;
}

export function reasoningShare(requests: StreamMeasure[]): number | null {
  const toolRounds = requests.filter((q) => q.toolCalls.length > 0);
  const output = toolRounds.reduce((sum, q) => sum + q.completionTokens, 0);
  if (output === 0) return null;
  return toolRounds.reduce((sum, q) => sum + q.reasoningTokens, 0) / output;
}

export function summarize(runs: RunMeasure[]): Summary {
  return {
    runs: runs.length,
    chatTtftMs: median(runs.map((r) => r.chat.ttftMs)),
    chatTokensPerSecond: median(runs.map((r) => r.chat.tokensPerSecond)),
    chatWallMs: median(runs.map((r) => r.chat.wallMs)),
    loopFirstTtftMs: median(
      runs.map((r) => r.loop.requests[0]?.ttftMs ?? null),
    ),
    loopLaterTtftMs: median(
      runs.flatMap((r) => r.loop.requests.slice(1).map((q) => q.ttftMs)),
    ),
    loopRequests: median(runs.map((r) => r.loop.requests.length)),
    loopWallMs: median(runs.map((r) => r.loop.wallMs)),
    loopsFinished: runs.filter((r) => r.loop.finished).length,
    ...thinkingVerdict(runs.flatMap((r) => r.loop.requests)),
  };
}

function thinkingVerdict(
  requests: StreamMeasure[],
): Pick<Summary, "toolRoundReasoningShare" | "thinkingOffForToolRounds"> {
  const share = reasoningShare(requests);
  return {
    toolRoundReasoningShare: share,
    thinkingOffForToolRounds: share === null ? null : share > 0.5,
  };
}

function share(value: number | null): string {
  return value === null ? "n/a" : `${Math.round(value * 100)}%`;
}

function formatRound(q: StreamMeasure, toolMs: number): string {
  return `prefill ${ms(q.prefillMs)} decode ${ms(q.decodeMs)} reasoning ${q.reasoningTokens}/${q.completionTokens} tool ${ms(toolMs)}`;
}

function ms(value: number | null): string {
  return value === null ? "n/a" : `${Math.round(value)} ms`;
}

function rate(value: number | null): string {
  return value === null ? "n/a" : `${value.toFixed(1)} tok/s`;
}

export function formatRun(index: number, run: RunMeasure): string {
  const first = run.loop.requests[0];
  const later = run.loop.requests.slice(1).map((q) => ms(q.ttftMs));
  return [
    `run ${index + 1}${index === 0 ? " (cold)" : ""}:`,
    `chat ttft ${ms(run.chat.ttftMs)}, ${rate(run.chat.tokensPerSecond)}, wall ${ms(run.chat.wallMs)};`,
    `loop ${run.loop.requests.length} requests, first ttft ${ms(first?.ttftMs ?? null)}, later ttft [${later.join(", ")}], wall ${ms(run.loop.wallMs)}${run.loop.finished ? "" : " (iteration cap)"}`,
    ...run.loop.requests.map(
      (q, i) =>
        `\n  round ${i + 1}: ${formatRound(q, run.loop.toolMs[i] ?? 0)}`,
    ),
  ].join(" ");
}

export function formatSummary(model: string, summary: Summary): string {
  return [
    `| ${model} | median of ${summary.runs} runs |`,
    "| --- | --- |",
    `| chat time to first token | ${ms(summary.chatTtftMs)} |`,
    `| chat tokens per second | ${rate(summary.chatTokensPerSecond)} |`,
    `| chat wall time | ${ms(summary.chatWallMs)} |`,
    `| tool loop first request ttft | ${ms(summary.loopFirstTtftMs)} |`,
    `| tool loop later request ttft | ${ms(summary.loopLaterTtftMs)} |`,
    `| tool loop requests | ${summary.loopRequests ?? "n/a"} |`,
    `| tool loop wall time | ${ms(summary.loopWallMs)} |`,
    `| tool loops finished | ${summary.loopsFinished} of ${summary.runs} |`,
    `| reasoning share of tool rounds | ${share(summary.toolRoundReasoningShare)} |`,
    `| turn thinking off for tool rounds | ${summary.thinkingOffForToolRounds === null ? "n/a" : summary.thinkingOffForToolRounds ? "yes" : "no"} |`,
  ].join("\n");
}

function arg(argv: string[], name: string): string | undefined {
  const i = argv.indexOf(name);
  return i >= 0 ? argv[i + 1] : undefined;
}

async function main(argv: string[]): Promise<void> {
  const base = arg(argv, "--base");
  const model = arg(argv, "--model");
  if (!base || !model) {
    console.error(
      "Usage: bun run latency.ts --base <url> --model <id> [--key <key>] [--runs 3] [--max-tokens 256] [--tool-round-thinking off] [--json <file>]",
    );
    process.exit(2);
  }
  const runs = Number(arg(argv, "--runs") ?? 3);
  const complete = streamComplete(base, model, {
    apiKey: arg(argv, "--key"),
    maxTokens: Number(arg(argv, "--max-tokens") ?? 256),
  });
  const measured: RunMeasure[] = [];
  for (let i = 0; i < runs; i++) {
    const run = {
      chat: await complete(CHAT_MESSAGES),
      loop: await runToolLoop(
        complete,
        4,
        undefined,
        arg(argv, "--tool-round-thinking") !== "off",
      ),
    };
    measured.push(run);
    console.log(formatRun(i, run));
  }
  const summary = summarize(measured);
  console.log(`\n${formatSummary(model, summary)}`);
  const json = arg(argv, "--json");
  if (json) {
    await Bun.write(
      json,
      JSON.stringify({ base, model, summary, runs: measured }, null, 2),
    );
  }
}

if (import.meta.main) {
  await main(process.argv.slice(2));
}
