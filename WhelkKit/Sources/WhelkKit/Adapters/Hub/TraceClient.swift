import Foundation

public struct TraceTokens: Equatable, Sendable, Decodable {
  public let promptTokens: Int64
  public let completionTokens: Int64
  public let totalTokens: Int64

  public init(promptTokens: Int64, completionTokens: Int64, totalTokens: Int64) {
    self.promptTokens = promptTokens
    self.completionTokens = completionTokens
    self.totalTokens = totalTokens
  }

  enum CodingKeys: String, CodingKey {
    case promptTokens = "prompt_tokens"
    case completionTokens = "completion_tokens"
    case totalTokens = "total_tokens"
  }
}

public struct TraceToolCall: Equatable, Sendable, Decodable, Identifiable {
  public let toolCallId: String
  public let name: String
  public let connector: String?
  public let durationMs: Int64?
  public let status: String?
  public let rung: String?
  public let approvalRequested: Bool

  public var id: String { toolCallId }

  public init(
    toolCallId: String, name: String, connector: String?, durationMs: Int64?, status: String?,
    rung: String?, approvalRequested: Bool
  ) {
    self.toolCallId = toolCallId
    self.name = name
    self.connector = connector
    self.durationMs = durationMs
    self.status = status
    self.rung = rung
    self.approvalRequested = approvalRequested
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    toolCallId = try container.decode(String.self, forKey: .toolCallId)
    name = try container.decode(String.self, forKey: .name)
    connector = try container.decodeIfPresent(String.self, forKey: .connector)
    durationMs = try container.decodeIfPresent(Int64.self, forKey: .durationMs)
    status = try container.decodeIfPresent(String.self, forKey: .status)
    rung = try container.decodeIfPresent(String.self, forKey: .rung)
    approvalRequested =
      try container.decodeIfPresent(Bool.self, forKey: .approvalRequested) ?? false
  }

  enum CodingKeys: String, CodingKey {
    case toolCallId = "tool_call_id"
    case name, connector, status, rung
    case durationMs = "duration_ms"
    case approvalRequested = "approval_requested"
  }
}

public struct TraceTurn: Equatable, Sendable, Decodable, Identifiable {
  public let messageId: String
  public let startedAtMs: Int64
  public let endedAtMs: Int64?
  public let model: String?
  public let server: String?
  public let stopReason: String?
  public let tokens: TraceTokens?
  public let toolCalls: [TraceToolCall]
  public let errors: [String]
  public let reverts: [String]

  public var id: String { messageId }

  public init(
    messageId: String, startedAtMs: Int64, endedAtMs: Int64?, model: String?, server: String?,
    stopReason: String?, tokens: TraceTokens?, toolCalls: [TraceToolCall], errors: [String],
    reverts: [String]
  ) {
    self.messageId = messageId
    self.startedAtMs = startedAtMs
    self.endedAtMs = endedAtMs
    self.model = model
    self.server = server
    self.stopReason = stopReason
    self.tokens = tokens
    self.toolCalls = toolCalls
    self.errors = errors
    self.reverts = reverts
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    messageId = try container.decode(String.self, forKey: .messageId)
    startedAtMs = try container.decodeIfPresent(Int64.self, forKey: .startedAtMs) ?? 0
    endedAtMs = try container.decodeIfPresent(Int64.self, forKey: .endedAtMs)
    model = try container.decodeIfPresent(String.self, forKey: .model)
    server = try container.decodeIfPresent(String.self, forKey: .server)
    stopReason = try container.decodeIfPresent(String.self, forKey: .stopReason)
    tokens = try container.decodeIfPresent(TraceTokens.self, forKey: .tokens)
    toolCalls = try container.decodeIfPresent([TraceToolCall].self, forKey: .toolCalls) ?? []
    errors = try container.decodeIfPresent([String].self, forKey: .errors) ?? []
    reverts = try container.decodeIfPresent([String].self, forKey: .reverts) ?? []
  }

  enum CodingKeys: String, CodingKey {
    case model, server, tokens, errors, reverts
    case messageId = "message_id"
    case startedAtMs = "started_at_ms"
    case endedAtMs = "ended_at_ms"
    case stopReason = "stop_reason"
    case toolCalls = "tool_calls"
  }
}

public struct RunTrace: Equatable, Sendable, Decodable {
  public let sessionId: String
  public let turns: [TraceTurn]

  public init(sessionId: String, turns: [TraceTurn]) {
    self.sessionId = sessionId
    self.turns = turns
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    sessionId = try container.decode(String.self, forKey: .sessionId)
    turns = try container.decodeIfPresent([TraceTurn].self, forKey: .turns) ?? []
  }

  enum CodingKeys: String, CodingKey {
    case turns
    case sessionId = "session_id"
  }
}

public struct TraceClient: Sendable {
  public static func trace(
    id: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> RunTrace {
    let body = try await ServerModelsClient.send(
      "GET", "session/\(id)/trace", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    guard let trace = try? JSONDecoder().decode(RunTrace.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return trace
  }
}
