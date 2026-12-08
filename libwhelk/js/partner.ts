export const DISCOVERY_PATH = "/.well-known/whelk";

export class WhelkServerUnavailable extends Error {
  constructor(message: string) {
    super(message);
    this.name = "WhelkServerUnavailable";
  }
}

export class PartnerError extends Error {
  status: number | null;
  constructor(message: string, status: number | null = null) {
    super(message);
    this.name = "PartnerError";
    this.status = status;
  }
}

export interface PartnerOptions {
  timeoutMs?: number;
}

export interface ReplayOptions {
  endpoint?: string;
  judge?: string;
  judgeEndpoint?: string;
}

function replayBody(
  archive: Record<string, any>,
  model: string,
  options: ReplayOptions,
): Record<string, any> {
  const body: Record<string, any> = { archive, model };
  if (options.endpoint) body.model_endpoint = options.endpoint;
  if (options.judge) {
    body.judge = { model: options.judge };
    if (options.judgeEndpoint) body.judge.model_endpoint = options.judgeEndpoint;
  }
  return body;
}

export class Partner {
  readonly serverUrl: string;
  readonly grant: string;
  private readonly timeoutMs: number;

  constructor(serverUrl: string, grant: string, options: PartnerOptions = {}) {
    const trimmed = (serverUrl ?? "").trim();
    if (!trimmed) {
      throw new WhelkServerUnavailable(
        "No Whelk Server is configured. Whelk runs inference on a server you run, " +
          "and this SDK never routes to a cloud provider. Set the server address a " +
          "partner grant was minted for.",
      );
    }
    if (!grant || !grant.trim()) {
      throw new PartnerError(
        "No partner grant. Mint one on the server with `whelk partner grant` and " +
          "pass it here as the bearer token.",
      );
    }
    if (!/^https?:\/\//i.test(trimmed)) {
      throw new PartnerError(
        `A Whelk Server address must start with http:// or https://. Got ${JSON.stringify(trimmed)}.`,
      );
    }
    this.serverUrl = trimmed.replace(/\/+$/, "");
    this.grant = grant.trim();
    this.timeoutMs = options.timeoutMs ?? 300_000;
  }

  capabilities(): Promise<Record<string, any>> {
    return this.request("GET", DISCOVERY_PATH, undefined, false);
  }

  async models(): Promise<Record<string, any>[]> {
    const answer = await this.request("GET", "/v1/models", undefined, true);
    return (answer.data as Record<string, any>[]) ?? [];
  }

  async chat(
    model: string,
    messages: Record<string, any>[],
    params: Record<string, any> = {},
  ): Promise<Record<string, any>> {
    refuseStream(params);
    return this.request(
      "POST",
      "/v1/chat/completions",
      { model, messages, ...params },
      true,
    );
  }

  embeddings(model: string, input: any): Promise<Record<string, any>> {
    return this.request("POST", "/v1/embeddings", { model, input }, true);
  }

  replay(
    archive: Record<string, any>,
    model: string,
    options: ReplayOptions = {},
  ): Promise<Record<string, any>> {
    return this.request("POST", "/replay", replayBody(archive, model, options), true);
  }

  private async request(
    method: string,
    path: string,
    body: Record<string, any> | undefined,
    auth: boolean,
  ): Promise<Record<string, any>> {
    const headers: Record<string, string> = {};
    if (auth) headers.Authorization = `Bearer ${this.grant}`;
    if (body !== undefined) headers["Content-Type"] = "application/json";

    let response: Response;
    let text: string;
    try {
      response = await fetch(`${this.serverUrl}${path}`, {
        method,
        headers,
        redirect: "manual",
        body: body === undefined ? undefined : JSON.stringify(body),
        signal: AbortSignal.timeout(this.timeoutMs),
      });
      text = await response.text();
    } catch (cause) {
      throw this.reachError(cause as Error);
    }

    if (
      response.type === "opaqueredirect" ||
      (response.status >= 300 && response.status < 400)
    ) {
      throw new PartnerError(
        `The address at ${this.serverUrl} answered a redirect. A partner grant is bound to ` +
          `one server, so this client does not follow redirects. Point it at the server the ` +
          `grant was minted for.`,
      );
    }

    if (!response.ok) {
      throw new PartnerError(
        serverMessage(text) ??
          `the server refused this call (${response.status}).`,
        response.status,
      );
    }
    const contentType = response.headers.get("content-type") ?? "";
    if (text && !contentType.includes("json")) {
      throw new PartnerError(
        `The server answered ${contentType || "no content type"}, not JSON. This client reads ` +
          `one whole answer; call without stream: true, which returns an event stream.`,
      );
    }
    return text ? JSON.parse(text) : {};
  }

  private reachError(cause: Error): PartnerError {
    if (cause.name === "TimeoutError") {
      return new PartnerError(
        `Your Whelk Server at ${this.serverUrl} did not answer within ` +
          `${Math.round(this.timeoutMs / 1000)}s. A local model may still be generating a long ` +
          `answer; raise timeoutMs or try again.`,
      );
    }
    return new PartnerError(
      `Can't reach your Whelk Server at ${this.serverUrl}. Is it running and ` +
        `reachable from here? (${cause.message})`,
    );
  }
}

function refuseStream(params: Record<string, any>): void {
  if (params.stream) {
    throw new PartnerError(
      "This client reads one whole answer, so it does not support stream: true. A streamed " +
        "call would run a whole generation on the server and then be discarded here. Call " +
        "without stream, or read the SSE stream yourself.",
    );
  }
}

function serverMessage(text: string): string | null {
  try {
    const payload = JSON.parse(text);
    const reported = payload?.error;
    if (reported && typeof reported === "object") {
      return typeof reported.message === "string" ? reported.message : null;
    }
    return typeof reported === "string" ? reported : null;
  } catch {
    return null;
  }
}
