export const ABI_VERSION: number;

export class WhelkError extends Error {
  constructor(message: string);
}

export interface LoggedEvent {
  timestampMs: number | null;
  event: string | object;
}

export function abiVersion(): number;

export function version(): string;

export function foldEventLog(entries: LoggedEvent[]): Record<string, unknown>;

export function decodePairingCode(raw: string): Record<string, unknown>;

export function parseCommand(line: string): Record<string, unknown>;
export function replayScript(
  archive: string | Record<string, unknown>,
): Record<string, unknown>[];
export function score(
  reference: string | Record<string, unknown>,
  candidate: string | Record<string, unknown>,
): Record<string, unknown>;

export class ServerError extends WhelkError {
  readonly reason: string | null;
  readonly underlying: string | null;
}

export interface Model {
  id: string;
  cloud: boolean;
}

export interface ChatMessage {
  role: "user" | "assistant";
  content: string;
}

export interface WorkRequest {
  workspace: string;
  model: string;
  prompt: string;
  system_prompt?: string;
  policy?: string;
}

export interface ChatRequest {
  model: string;
  messages: ChatMessage[];
  system?: string;
  images?: string[];
  conversation?: string;
}

export class Server {
  constructor(baseUrl: string, token?: string | null);
  models(): Promise<Model[]>;
  startWork(request: WorkRequest): Promise<Work>;
  resume(sessionId: string, cursor?: number): Work;
  chat(request: ChatRequest): AsyncGenerator<Record<string, unknown>>;
  startRun(config: Record<string, unknown>): Promise<Run>;
}

export class Work {
  readonly id: string;
  readonly cursor: number;
  events(): AsyncGenerator<Record<string, unknown>>;
  send(text: string): Promise<void>;
  answer(requestId: string, optionId: string): Promise<void>;
  setModel(model: string): Promise<void>;
  cancel(): Promise<void>;
  end(): Promise<void>;
  close(): void;
}

export class Run {
  readonly id: string;
  events(): AsyncGenerator<Record<string, unknown>>;
  result(): Promise<Record<string, unknown>>;
  cancel(): Promise<void>;
  close(): void;
}
