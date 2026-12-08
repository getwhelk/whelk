import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import koffi from "koffi";

export const ABI_VERSION = 4;

export class WhelkError extends Error {
  constructor(message) {
    super(message);
    this.name = "WhelkError";
  }
}

export class ServerError extends WhelkError {
  constructor(error) {
    super(error.sentence || "Whelk Server refused the call.");
    this.name = "ServerError";
    this.reason = error.reason ?? null;
    this.underlying = error.underlying ?? null;
  }
}

function suffix() {
  if (process.platform === "darwin") return "dylib";
  if (process.platform === "win32") return "dll";
  return "so";
}

function candidates() {
  const here = dirname(fileURLToPath(import.meta.url));
  const name = `libwhelk.${suffix()}`;
  return [
    join(here, name),
    join(here, "..", "..", "target", "release", name),
    join(here, "..", "..", "target", "debug", name),
  ];
}

let loaded = null;

function open(path) {
  let library;
  try {
    library = koffi.load(path);
  } catch (problem) {
    throw new WhelkError(
      `libwhelk at ${path} could not be loaded (${problem}). ` +
        "It may be built for a different architecture.",
    );
  }
  const free = library.func("void whelk_string_free(void *)");
  const owned = koffi.disposable(null, "str", free);
  const symbols = {
    whelk_abi_version: library.func("uint32_t whelk_abi_version()"),
    whelk_version: library.func("whelk_version", owned, []),
    whelk_fold_event_log: library.func("whelk_fold_event_log", owned, [
      "const char *",
    ]),
    whelk_decode_pairing_code: library.func(
      "whelk_decode_pairing_code",
      owned,
      ["const char *"],
    ),
    whelk_parse_command: library.func("whelk_parse_command", owned, [
      "const char *",
    ]),
    whelk_replay_script: library.func("whelk_replay_script", owned, [
      "const char *",
    ]),
    whelk_score: library.func("whelk_score", owned, [
      "const char *",
      "const char *",
    ]),
    whelk_string_free: free,
    whelk_models: library.func("whelk_models", owned, ["const char *"]),
    whelk_work_start: library.func("whelk_work_start", "void *", [
      "const char *",
      "const char *",
      koffi.out(koffi.pointer("void *")),
    ]),
    whelk_work_resume: library.func("whelk_work_resume", "void *", [
      "const char *",
      "const char *",
      "int64_t",
    ]),
    whelk_work_id: library.func("whelk_work_id", owned, ["void *"]),
    whelk_work_cursor: library.func("whelk_work_cursor", "int64_t", ["void *"]),
    whelk_work_next_event: library.func("whelk_work_next_event", owned, [
      "void *",
    ]),
    whelk_work_send: library.func("whelk_work_send", owned, [
      "void *",
      "const char *",
    ]),
    whelk_work_answer: library.func("whelk_work_answer", owned, [
      "void *",
      "const char *",
      "const char *",
    ]),
    whelk_work_set_model: library.func("whelk_work_set_model", owned, [
      "void *",
      "const char *",
    ]),
    whelk_work_cancel: library.func("whelk_work_cancel", owned, ["void *"]),
    whelk_work_end: library.func("whelk_work_end", owned, ["void *"]),
    whelk_work_free: library.func("void whelk_work_free(void *)"),
    whelk_chat_start: library.func("whelk_chat_start", "void *", [
      "const char *",
      "const char *",
    ]),
    whelk_chat_next_event: library.func("whelk_chat_next_event", owned, [
      "void *",
    ]),
    whelk_chat_free: library.func("void whelk_chat_free(void *)"),
    whelk_run_start: library.func("whelk_run_start", "void *", [
      "const char *",
      "const char *",
      koffi.out(koffi.pointer("void *")),
    ]),
    whelk_run_id: library.func("whelk_run_id", owned, ["void *"]),
    whelk_run_next_event: library.func("whelk_run_next_event", owned, [
      "void *",
    ]),
    whelk_run_result: library.func("whelk_run_result", owned, ["void *"]),
    whelk_run_cancel: library.func("whelk_run_cancel", owned, ["void *"]),
    whelk_run_free: library.func("void whelk_run_free(void *)"),
  };
  const found = symbols.whelk_abi_version();
  if (found !== ABI_VERSION) {
    throw new WhelkError(
      `libwhelk implements ABI ${found} and this package is written against ` +
        `ABI ${ABI_VERSION}. Install the matching pair.`,
    );
  }
  return symbols;
}

function load() {
  if (loaded) return loaded;

  const named = process.env.WHELK_LIBRARY;
  if (named) {
    loaded = open(named);
    return loaded;
  }

  const looked = [];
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

function answered(text, what) {
  if (text === null || text === undefined) {
    throw new WhelkError(
      `the core could not read this ${what}. It may be newer than this library.`,
    );
  }
  return text;
}

export function abiVersion() {
  return load().whelk_abi_version();
}

export function version() {
  return answered(load().whelk_version(), "version");
}

export function foldEventLog(entries) {
  const payload = entries.map(({ timestampMs, event }) => ({
    timestamp_ms: timestampMs,
    event_json: typeof event === "string" ? event : JSON.stringify(event),
  }));
  return JSON.parse(
    answered(load().whelk_fold_event_log(JSON.stringify(payload)), "event log"),
  );
}

export function decodePairingCode(raw) {
  return JSON.parse(
    answered(load().whelk_decode_pairing_code(raw), "pairing code"),
  );
}

export function parseCommand(line) {
  return JSON.parse(answered(load().whelk_parse_command(line), "command"));
}

function archiveText(archive) {
  return typeof archive === "string" ? archive : JSON.stringify(archive);
}

export function replayScript(archive) {
  return JSON.parse(
    answered(
      load().whelk_replay_script(archiveText(archive)),
      "session archive",
    ),
  );
}

export function score(reference, candidate) {
  return JSON.parse(
    answered(
      load().whelk_score(archiveText(reference), archiveText(candidate)),
      "session archive",
    ),
  );
}

function offThread(fn, ...args) {
  return new Promise((resolve, reject) => {
    fn.async(...args, (problem, result) =>
      problem ? reject(problem) : resolve(result),
    );
  });
}

function checked(text, what) {
  const answer = JSON.parse(answered(text, what));
  if (answer && typeof answer === "object" && "error" in answer) {
    throw new ServerError(answer.error);
  }
  return answer;
}

export class Server {
  constructor(baseUrl, token = null) {
    this.json = JSON.stringify({ base_url: baseUrl, token });
  }

  async models() {
    const symbols = load();
    return checked(await offThread(symbols.whelk_models, this.json), "server")
      .models;
  }

  async startWork(request) {
    const symbols = load();
    const error = [null];
    const handle = await offThread(
      symbols.whelk_work_start,
      this.json,
      JSON.stringify(request),
      error,
    );
    if (!handle) {
      if (error[0]) {
        const text = koffi.decode(error[0], "char", -1);
        symbols.whelk_string_free(error[0]);
        checked(text, "server");
      }
      throw new WhelkError("the Work session request could not be read.");
    }
    return new Work(handle);
  }

  resume(sessionId, cursor = -1) {
    const handle = load().whelk_work_resume(this.json, sessionId, cursor);
    if (!handle) throw new WhelkError("the session id could not be read.");
    return new Work(handle);
  }

  async *chat(request) {
    const symbols = load();
    const handle = symbols.whelk_chat_start(this.json, JSON.stringify(request));
    if (!handle) throw new WhelkError("the chat request could not be read.");
    try {
      while (true) {
        const step = checked(
          await offThread(symbols.whelk_chat_next_event, handle),
          "chat",
        );
        if (step.end) return;
        yield step.event;
      }
    } finally {
      symbols.whelk_chat_free(handle);
    }
  }

  async startRun(config) {
    const symbols = load();
    const error = [null];
    const handle = await offThread(
      symbols.whelk_run_start,
      this.json,
      JSON.stringify(config),
      error,
    );
    if (!handle) {
      if (error[0]) {
        const text = koffi.decode(error[0], "char", -1);
        symbols.whelk_string_free(error[0]);
        checked(text, "server");
      }
      throw new WhelkError("the run request could not be read.");
    }
    return new Run(handle);
  }
}

export class Work {
  constructor(handle) {
    this.handle = handle;
  }

  live() {
    if (!this.handle)
      throw new WhelkError("this Work session handle is closed.");
    return this.handle;
  }

  get id() {
    return answered(load().whelk_work_id(this.live()), "session");
  }

  get cursor() {
    return Number(load().whelk_work_cursor(this.live()));
  }

  async *events() {
    const symbols = load();
    while (true) {
      const step = checked(
        await offThread(symbols.whelk_work_next_event, this.live()),
        "session",
      );
      if (step.end) return;
      yield step.event;
    }
  }

  async send(text) {
    checked(
      await offThread(load().whelk_work_send, this.live(), text),
      "session",
    );
  }

  async answer(requestId, optionId) {
    checked(
      await offThread(
        load().whelk_work_answer,
        this.live(),
        requestId,
        optionId,
      ),
      "session",
    );
  }

  async setModel(model) {
    checked(
      await offThread(load().whelk_work_set_model, this.live(), model),
      "session",
    );
  }

  async cancel() {
    checked(await offThread(load().whelk_work_cancel, this.live()), "session");
  }

  async end() {
    checked(await offThread(load().whelk_work_end, this.live()), "session");
  }

  close() {
    if (this.handle) {
      load().whelk_work_free(this.handle);
      this.handle = null;
    }
  }
}

export class Run {
  constructor(handle) {
    this.handle = handle;
  }

  live() {
    if (!this.handle) throw new WhelkError("this run handle is closed.");
    return this.handle;
  }

  get id() {
    return answered(load().whelk_run_id(this.live()), "run");
  }

  async *events() {
    const symbols = load();
    while (true) {
      const step = checked(
        await offThread(symbols.whelk_run_next_event, this.live()),
        "run",
      );
      if (step.end) return;
      yield step.event;
    }
  }

  async result() {
    return checked(
      await offThread(load().whelk_run_result, this.live()),
      "run",
    );
  }

  async cancel() {
    checked(await offThread(load().whelk_run_cancel, this.live()), "run");
  }

  close() {
    if (this.handle) {
      load().whelk_run_free(this.handle);
      this.handle = null;
    }
  }
}
