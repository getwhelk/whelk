import { existsSync } from "node:fs";

import { CString, dlopen, FFIType, ptr, suffix } from "bun:ffi";

export const ABI_VERSION = 4;

export class WhelkError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "WhelkError";
  }
}

export class ServerError extends WhelkError {
  readonly reason: string | null;
  readonly underlying: string | null;

  constructor(error: {
    reason?: string | null;
    sentence?: string;
    underlying?: string | null;
  }) {
    super(error.sentence || "Whelk Server refused the call.");
    this.name = "ServerError";
    this.reason = error.reason ?? null;
    this.underlying = error.underlying ?? null;
  }
}

const SYMBOLS = {
  whelk_abi_version: { args: [], returns: FFIType.u32 },
  whelk_version: { args: [], returns: FFIType.ptr },
  whelk_string_free: { args: [FFIType.ptr], returns: FFIType.void },
  whelk_fold_event_log: { args: [FFIType.cstring], returns: FFIType.ptr },
  whelk_decode_pairing_code: { args: [FFIType.cstring], returns: FFIType.ptr },
  whelk_parse_command: { args: [FFIType.cstring], returns: FFIType.ptr },
  whelk_replay_script: { args: [FFIType.cstring], returns: FFIType.ptr },
  whelk_score: {
    args: [FFIType.cstring, FFIType.cstring],
    returns: FFIType.ptr,
  },
  whelk_models: { args: [FFIType.cstring], returns: FFIType.ptr },
  whelk_work_start: {
    args: [FFIType.cstring, FFIType.cstring, FFIType.ptr],
    returns: FFIType.ptr,
  },
  whelk_work_resume: {
    args: [FFIType.cstring, FFIType.cstring, FFIType.i64],
    returns: FFIType.ptr,
  },
  whelk_work_id: { args: [FFIType.ptr], returns: FFIType.ptr },
  whelk_work_cursor: { args: [FFIType.ptr], returns: FFIType.i64_fast },
  whelk_work_next_event: { args: [FFIType.ptr], returns: FFIType.ptr },
  whelk_work_send: {
    args: [FFIType.ptr, FFIType.cstring],
    returns: FFIType.ptr,
  },
  whelk_work_answer: {
    args: [FFIType.ptr, FFIType.cstring, FFIType.cstring],
    returns: FFIType.ptr,
  },
  whelk_work_set_model: {
    args: [FFIType.ptr, FFIType.cstring],
    returns: FFIType.ptr,
  },
  whelk_work_cancel: { args: [FFIType.ptr], returns: FFIType.ptr },
  whelk_work_end: { args: [FFIType.ptr], returns: FFIType.ptr },
  whelk_work_free: { args: [FFIType.ptr], returns: FFIType.void },
  whelk_chat_start: {
    args: [FFIType.cstring, FFIType.cstring],
    returns: FFIType.ptr,
  },
  whelk_chat_next_event: { args: [FFIType.ptr], returns: FFIType.ptr },
  whelk_chat_free: { args: [FFIType.ptr], returns: FFIType.void },
  whelk_run_start: {
    args: [FFIType.cstring, FFIType.cstring, FFIType.ptr],
    returns: FFIType.ptr,
  },
  whelk_run_id: { args: [FFIType.ptr], returns: FFIType.ptr },
  whelk_run_next_event: { args: [FFIType.ptr], returns: FFIType.ptr },
  whelk_run_result: { args: [FFIType.ptr], returns: FFIType.ptr },
  whelk_run_cancel: { args: [FFIType.ptr], returns: FFIType.ptr },
  whelk_run_free: { args: [FFIType.ptr], returns: FFIType.void },
} as const;

function candidates(): string[] {
  const here = new URL(".", import.meta.url).pathname;
  return [
    `${here}libwhelk.${suffix}`,
    `${here}../../target/release/libwhelk.${suffix}`,
    `${here}../../target/debug/libwhelk.${suffix}`,
  ];
}

type Library = ReturnType<typeof dlopen<typeof SYMBOLS>>;
let loaded: Library | null = null;

function open(path: string): Library {
  let library: Library;
  try {
    library = dlopen(path, SYMBOLS);
  } catch (problem) {
    throw new WhelkError(
      `libwhelk at ${path} could not be loaded (${problem}). ` +
        "It may be built for a different architecture.",
    );
  }
  const found = library.symbols.whelk_abi_version();
  if (found !== ABI_VERSION) {
    throw new WhelkError(
      `libwhelk implements ABI ${found} and this package is written against ` +
        `ABI ${ABI_VERSION}. Install the matching pair.`,
    );
  }
  return library;
}

function load(): Library {
  if (loaded) return loaded;

  const named = process.env.WHELK_LIBRARY;
  if (named) {
    loaded = open(named);
    return loaded;
  }

  const looked: string[] = [];
  for (const candidate of candidates()) {
    looked.push(candidate);
    if (!existsSync(candidate)) continue;
    loaded = open(candidate);
    return loaded;
  }
  throw new WhelkError(
    "libwhelk was not found. Build it with " +
      "`cargo build --manifest-path libwhelk/Cargo.toml`, or set WHELK_LIBRARY " +
      `to the library file. Looked in: ${looked.join(", ")}`,
  );
}

function take(pointer: number | null, what: string): string {
  if (!pointer) {
    throw new WhelkError(
      `the core could not read this ${what}. It may be newer than this library.`,
    );
  }
  try {
    return new CString(pointer).toString();
  } finally {
    load().symbols.whelk_string_free(pointer);
  }
}

function cstring(text: string): Buffer {
  return Buffer.from(`${text}\0`, "utf8");
}

export function abiVersion(): number {
  return load().symbols.whelk_abi_version();
}

export function version(): string {
  return take(load().symbols.whelk_version(), "version");
}

export interface LoggedEvent {
  timestampMs: number | null;
  event: string | object;
}

export function foldEventLog(entries: LoggedEvent[]): Record<string, unknown> {
  const payload = entries.map(({ timestampMs, event }) => ({
    timestamp_ms: timestampMs,
    event_json: typeof event === "string" ? event : JSON.stringify(event),
  }));
  return JSON.parse(
    take(
      load().symbols.whelk_fold_event_log(cstring(JSON.stringify(payload))),
      "event log",
    ),
  );
}

export function decodePairingCode(raw: string): Record<string, unknown> {
  return JSON.parse(
    take(
      load().symbols.whelk_decode_pairing_code(cstring(raw)),
      "pairing code",
    ),
  );
}

export function parseCommand(line: string): Record<string, unknown> {
  return JSON.parse(
    take(load().symbols.whelk_parse_command(cstring(line)), "command"),
  );
}

function archiveText(archive: string | Record<string, unknown>): string {
  return typeof archive === "string" ? archive : JSON.stringify(archive);
}

export function replayScript(
  archive: string | Record<string, unknown>,
): Record<string, unknown>[] {
  return JSON.parse(
    take(
      load().symbols.whelk_replay_script(cstring(archiveText(archive))),
      "session archive",
    ),
  );
}

export function score(
  reference: string | Record<string, unknown>,
  candidate: string | Record<string, unknown>,
): Record<string, unknown> {
  return JSON.parse(
    take(
      load().symbols.whelk_score(
        cstring(archiveText(reference)),
        cstring(archiveText(candidate)),
      ),
      "session archive",
    ),
  );
}

function answered(pointer: number | null, what: string): Record<string, any> {
  const answer = JSON.parse(take(pointer, what));
  if (answer && typeof answer === "object" && "error" in answer) {
    throw new ServerError(answer.error);
  }
  return answer;
}

export type Model = { id: string; cloud: boolean };
export type ChatMessage = { role: "user" | "assistant"; content: string };

export class Server {
  private readonly json: string;

  constructor(baseUrl: string, token: string | null = null) {
    this.json = JSON.stringify({ base_url: baseUrl, token });
  }

  models(): Model[] {
    return answered(load().symbols.whelk_models(cstring(this.json)), "server")
      .models;
  }

  startWork(request: {
    workspace: string;
    model: string;
    prompt: string;
    system_prompt?: string;
    policy?: string;
  }): Work {
    const error = new BigUint64Array(1);
    const handle = load().symbols.whelk_work_start(
      cstring(this.json),
      cstring(JSON.stringify(request)),
      ptr(error),
    );
    if (!handle) {
      if (error[0]) answered(Number(error[0]), "server");
      throw new WhelkError("the Work session request could not be read.");
    }
    return new Work(handle);
  }

  resume(sessionId: string, cursor = -1): Work {
    const handle = load().symbols.whelk_work_resume(
      cstring(this.json),
      cstring(sessionId),
      BigInt(cursor),
    );
    if (!handle) throw new WhelkError("the session id could not be read.");
    return new Work(handle);
  }

  *chat(request: {
    model: string;
    messages: ChatMessage[];
    system?: string;
    images?: string[];
    conversation?: string;
  }): Generator<Record<string, any>> {
    const symbols = load().symbols;
    const handle = symbols.whelk_chat_start(
      cstring(this.json),
      cstring(JSON.stringify(request)),
    );
    if (!handle) throw new WhelkError("the chat request could not be read.");
    try {
      while (true) {
        const step = answered(symbols.whelk_chat_next_event(handle), "chat");
        if (step.end) return;
        yield step.event;
      }
    } finally {
      symbols.whelk_chat_free(handle);
    }
  }

  startRun(config: Record<string, unknown>): Run {
    const error = new BigUint64Array(1);
    const handle = load().symbols.whelk_run_start(
      cstring(this.json),
      cstring(JSON.stringify(config)),
      ptr(error),
    );
    if (!handle) {
      if (error[0]) answered(Number(error[0]), "server");
      throw new WhelkError("the run request could not be read.");
    }
    return new Run(handle);
  }
}

export class Work {
  private handle: number | null;

  constructor(handle: number) {
    this.handle = handle;
  }

  private live(): number {
    if (!this.handle)
      throw new WhelkError("this Work session handle is closed.");
    return this.handle;
  }

  get id(): string {
    return take(load().symbols.whelk_work_id(this.live()), "session");
  }

  get cursor(): number {
    return Number(load().symbols.whelk_work_cursor(this.live()));
  }

  *events(): Generator<Record<string, any>> {
    while (true) {
      const step = answered(
        load().symbols.whelk_work_next_event(this.live()),
        "session",
      );
      if (step.end) return;
      yield step.event;
    }
  }

  send(text: string): void {
    answered(
      load().symbols.whelk_work_send(this.live(), cstring(text)),
      "session",
    );
  }

  answer(requestId: string, optionId: string): void {
    answered(
      load().symbols.whelk_work_answer(
        this.live(),
        cstring(requestId),
        cstring(optionId),
      ),
      "session",
    );
  }

  setModel(model: string): void {
    answered(
      load().symbols.whelk_work_set_model(this.live(), cstring(model)),
      "session",
    );
  }

  cancel(): void {
    answered(load().symbols.whelk_work_cancel(this.live()), "session");
  }

  end(): void {
    answered(load().symbols.whelk_work_end(this.live()), "session");
  }

  close(): void {
    if (this.handle) {
      load().symbols.whelk_work_free(this.handle);
      this.handle = null;
    }
  }
}

export class Run {
  private handle: number | null;

  constructor(handle: number) {
    this.handle = handle;
  }

  private live(): number {
    if (!this.handle) throw new WhelkError("this run handle is closed.");
    return this.handle;
  }

  get id(): string {
    return take(load().symbols.whelk_run_id(this.live()), "run");
  }

  *events(): Generator<Record<string, any>> {
    while (true) {
      const step = answered(
        load().symbols.whelk_run_next_event(this.live()),
        "run",
      );
      if (step.end) return;
      yield step.event;
    }
  }

  result(): Record<string, any> {
    return answered(load().symbols.whelk_run_result(this.live()), "run");
  }

  cancel(): void {
    answered(load().symbols.whelk_run_cancel(this.live()), "run");
  }

  close(): void {
    if (this.handle) {
      load().symbols.whelk_run_free(this.handle);
      this.handle = null;
    }
  }
}
