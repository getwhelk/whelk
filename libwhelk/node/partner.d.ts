export const DISCOVERY_PATH: string;

export class WhelkServerUnavailable extends Error {
  constructor(message: string);
}

export class PartnerError extends Error {
  status: number | null;
  constructor(message: string, status?: number | null);
}

export interface PartnerOptions {
  timeoutMs?: number;
}

export class Partner {
  readonly serverUrl: string;
  readonly grant: string;
  constructor(serverUrl: string, grant: string, options?: PartnerOptions);
  capabilities(): Promise<Record<string, unknown>>;
  models(): Promise<Record<string, unknown>[]>;
  chat(
    model: string,
    messages: Record<string, unknown>[],
    params?: Record<string, unknown>,
  ): Promise<Record<string, unknown>>;
  replay(
    archive: Record<string, unknown>,
    model: string,
    options?: { endpoint?: string; judge?: string; judgeEndpoint?: string },
  ): Promise<Record<string, unknown>>;
  embeddings(model: string, input: unknown): Promise<Record<string, unknown>>;
}
