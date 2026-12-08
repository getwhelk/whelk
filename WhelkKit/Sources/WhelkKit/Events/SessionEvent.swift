import Foundation

public enum Role: String, Codable, Sendable {
  case user
  case assistant
  case system
  case tool
  case unknown

  public init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

public enum Channel: String, Codable, Sendable {
  case text
  case reasoning
  case unknown

  public init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

public enum StopReason: String, Codable, Sendable {
  case natural
  case length
  case toolUse = "tool_use"
  case cancelled
  case error
  case unknown

  public init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

public struct TokenUsage: Codable, Sendable, Equatable {
  public var promptTokens: Int?
  public var completionTokens: Int?
  public var totalTokens: Int?

  public init(promptTokens: Int? = nil, completionTokens: Int? = nil, totalTokens: Int? = nil) {
    self.promptTokens = promptTokens
    self.completionTokens = completionTokens
    self.totalTokens = totalTokens
  }

  private enum CodingKeys: String, CodingKey {
    case promptTokens = "prompt_tokens"
    case completionTokens = "completion_tokens"
    case totalTokens = "total_tokens"
  }
}

public func addingTokens(_ total: Int, _ count: Int) -> Int {
  let (sum, overflowed) = total.addingReportingOverflow(max(count, 0))
  return overflowed ? .max : sum
}

public struct AccessLabel: Codable, Sendable, Equatable, Hashable {
  public var label: String
  public var rank: UInt32

  public init(label: String, rank: UInt32) {
    self.label = label
    self.rank = rank
  }

  public init(from decoder: any Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    label = try container.decode(String.self, forKey: .label)
    rank = try container.decode(UInt32.self, forKey: .rank)
    if label.isEmpty {
      throw DecodingError.dataCorruptedError(
        forKey: .label, in: container, debugDescription: "an access label has a name")
    }
  }

  private enum CodingKeys: String, CodingKey {
    case label
    case rank
  }
}

extension KeyedDecodingContainer {
  func decodeAccess(forKey key: Key) -> AccessLabel? {
    (try? decodeIfPresent(AccessLabel.self, forKey: key)) ?? nil
  }
}

public struct MessageStart: Codable, Sendable, Equatable {
  public var messageID: MessageID
  public var role: Role
  public var model: String?
  public var server: String?
  public var supersedes: MessageID?
  public var access: AccessLabel?

  public init(
    messageID: MessageID,
    role: Role,
    model: String? = nil,
    server: String? = nil,
    supersedes: MessageID? = nil,
    access: AccessLabel? = nil
  ) {
    self.messageID = messageID
    self.role = role
    self.model = model
    self.server = server
    self.supersedes = supersedes
    self.access = access
  }

  public init(from decoder: any Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    messageID = try container.decode(MessageID.self, forKey: .messageID)
    role = try container.decode(Role.self, forKey: .role)
    model = try container.decodeIfPresent(String.self, forKey: .model)
    server = try container.decodeIfPresent(String.self, forKey: .server)
    supersedes = try container.decodeIfPresent(MessageID.self, forKey: .supersedes)
    access = container.decodeAccess(forKey: .access)
  }

  private enum CodingKeys: String, CodingKey {
    case messageID = "message_id"
    case role
    case model
    case server
    case supersedes
    case access
  }
}

public struct MessageDelta: Codable, Sendable, Equatable {
  public var messageID: MessageID
  public var channel: Channel
  public var text: String
  public var outputTokens: UInt32?

  public init(
    messageID: MessageID, channel: Channel = .text, text: String, outputTokens: UInt32? = nil
  ) {
    self.messageID = messageID
    self.channel = channel
    self.text = text
    self.outputTokens = outputTokens
  }

  private enum CodingKeys: String, CodingKey {
    case messageID = "message_id"
    case channel
    case text
    case outputTokens = "output_tokens"
  }
}

public struct MessageEnd: Codable, Sendable, Equatable {
  public var messageID: MessageID
  public var stopReason: StopReason
  public var usage: TokenUsage?

  public init(messageID: MessageID, stopReason: StopReason, usage: TokenUsage? = nil) {
    self.messageID = messageID
    self.stopReason = stopReason
    self.usage = usage
  }

  private enum CodingKeys: String, CodingKey {
    case messageID = "message_id"
    case stopReason = "stop_reason"
    case usage
  }
}

public struct ToolSource: Codable, Sendable, Equatable {
  public var connectorID: String
  public var badged: Bool
  public var tier: String?

  public init(connectorID: String, badged: Bool, tier: String? = nil) {
    self.connectorID = connectorID
    self.badged = badged
    self.tier = tier
  }

  private enum CodingKeys: String, CodingKey {
    case connectorID = "connector_id"
    case badged
    case tier
  }
}

public struct ToolCallStart: Codable, Sendable, Equatable {
  public var toolCallID: ToolCallID
  public var messageID: MessageID
  public var name: String
  public var source: ToolSource?
  public var access: AccessLabel?

  public init(
    toolCallID: ToolCallID, messageID: MessageID, name: String, source: ToolSource? = nil,
    access: AccessLabel? = nil
  ) {
    self.toolCallID = toolCallID
    self.messageID = messageID
    self.name = name
    self.source = source
    self.access = access
  }

  public init(from decoder: any Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    toolCallID = try container.decode(ToolCallID.self, forKey: .toolCallID)
    messageID = try container.decode(MessageID.self, forKey: .messageID)
    name = try container.decode(String.self, forKey: .name)
    source = try container.decodeIfPresent(ToolSource.self, forKey: .source)
    access = container.decodeAccess(forKey: .access)
  }

  private enum CodingKeys: String, CodingKey {
    case toolCallID = "tool_call_id"
    case messageID = "message_id"
    case name
    case source
    case access
  }
}

public struct ToolCallUpdate: Codable, Sendable, Equatable {
  public var toolCallID: ToolCallID
  public var argumentsFragment: String

  public init(toolCallID: ToolCallID, argumentsFragment: String) {
    self.toolCallID = toolCallID
    self.argumentsFragment = argumentsFragment
  }

  private enum CodingKeys: String, CodingKey {
    case toolCallID = "tool_call_id"
    case argumentsFragment = "arguments_fragment"
  }
}

public struct ToolCallOutput: Codable, Sendable, Equatable {
  public var toolCallID: ToolCallID
  public var text: String

  public init(toolCallID: ToolCallID, text: String) {
    self.toolCallID = toolCallID
    self.text = text
  }

  private enum CodingKeys: String, CodingKey {
    case toolCallID = "tool_call_id"
    case text
  }
}

public enum ToolCallStatus: String, Codable, Sendable {
  case completed
  case failed
  case cancelled
  case unknown

  public init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

public enum ToolResultPart: Codable, Sendable, Equatable {
  case text(String)
  case diff(path: String, diff: String)
  case terminal(command: String?, output: String, exitCode: Int?)
  case image(mediaType: String, data: String)

  private enum CodingKeys: String, CodingKey {
    case kind, text, path, diff, command, output, data
    case exitCode = "exit_code"
    case mediaType = "media_type"
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    switch try container.decode(String.self, forKey: .kind) {
    case "diff":
      self = .diff(
        path: try container.decode(String.self, forKey: .path),
        diff: try container.decode(String.self, forKey: .diff)
      )
    case "terminal":
      self = .terminal(
        command: try container.decodeIfPresent(String.self, forKey: .command),
        output: try container.decode(String.self, forKey: .output),
        exitCode: try container.decodeIfPresent(Int.self, forKey: .exitCode)
      )
    case "image":
      self = .image(
        mediaType: try container.decode(String.self, forKey: .mediaType),
        data: try container.decode(String.self, forKey: .data)
      )
    default:
      self = .text(try container.decodeIfPresent(String.self, forKey: .text) ?? "")
    }
  }

  public func encode(to encoder: Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    switch self {
    case .text(let text):
      try container.encode("text", forKey: .kind)
      try container.encode(text, forKey: .text)
    case .diff(let path, let diff):
      try container.encode("diff", forKey: .kind)
      try container.encode(path, forKey: .path)
      try container.encode(diff, forKey: .diff)
    case .terminal(let command, let output, let exitCode):
      try container.encode("terminal", forKey: .kind)
      try container.encodeIfPresent(command, forKey: .command)
      try container.encode(output, forKey: .output)
      try container.encodeIfPresent(exitCode, forKey: .exitCode)
    case .image(let mediaType, let data):
      try container.encode("image", forKey: .kind)
      try container.encode(mediaType, forKey: .mediaType)
      try container.encode(data, forKey: .data)
    }
  }
}

public struct ModelView: Codable, Sendable, Equatable {
  public var fields: [String]
  public var file: String?
  public var redacted: [Redacted]

  public init(fields: [String] = [], file: String? = nil, redacted: [Redacted] = []) {
    self.fields = fields
    self.file = file
    self.redacted = redacted
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    fields = try container.decodeIfPresent([String].self, forKey: .fields) ?? []
    file = try container.decodeIfPresent(String.self, forKey: .file)
    redacted = try container.decodeIfPresent([Redacted].self, forKey: .redacted) ?? []
  }

  public func encode(to encoder: Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    if !fields.isEmpty {
      try container.encode(fields, forKey: .fields)
    }
    try container.encodeIfPresent(file, forKey: .file)
    if !redacted.isEmpty {
      try container.encode(redacted, forKey: .redacted)
    }
  }

  private enum CodingKeys: String, CodingKey {
    case fields
    case file
    case redacted
  }
}

public struct Redacted: Codable, Sendable, Equatable {
  public var rule: String
  public var count: Int

  public init(rule: String, count: Int) {
    self.rule = rule
    self.count = count
  }
}

/// One line of the model-view note: a section that is present, with its value.
/// The client renders a caption and this value for each (WHK-1569). This mirrors
/// the Linux model_view_lines and the Android modelViewLines.
public enum ModelViewLine: Equatable, Hashable, Sendable {
  case fields(String)
  case file(String)
  case redactions(String)

  public var value: String {
    switch self {
    case .fields(let value): return value
    case .file(let value): return value
    case .redactions(let value): return value
    }
  }
}

extension ModelView {
  public var lines: [ModelViewLine] {
    var lines: [ModelViewLine] = []
    if !fields.isEmpty {
      lines.append(.fields(fields.joined(separator: ", ")))
    }
    if let file {
      lines.append(.file(file))
    }
    if !redacted.isEmpty {
      lines.append(.redactions(redacted.map { "\($0.rule): \($0.count)" }.joined(separator: ", ")))
    }
    return lines
  }
}

public struct ToolCallEnd: Codable, Sendable, Equatable {
  public var toolCallID: ToolCallID
  public var status: ToolCallStatus
  public var result: String?
  public var parts: [ToolResultPart]?
  public var modelView: ModelView?

  public init(
    toolCallID: ToolCallID,
    status: ToolCallStatus,
    result: String? = nil,
    parts: [ToolResultPart]? = nil,
    modelView: ModelView? = nil
  ) {
    self.toolCallID = toolCallID
    self.status = status
    self.result = result
    self.parts = parts
    self.modelView = modelView
  }

  private enum CodingKeys: String, CodingKey {
    case toolCallID = "tool_call_id"
    case status
    case result
    case parts
    case modelView = "model_view"
  }
}

public struct ChildSessionStart: Codable, Sendable, Equatable {
  public var toolCallID: ToolCallID
  public var sessionID: String
  public var prompt: String
  public var tools: [String]

  public init(toolCallID: ToolCallID, sessionID: String, prompt: String, tools: [String] = []) {
    self.toolCallID = toolCallID
    self.sessionID = sessionID
    self.prompt = prompt
    self.tools = tools
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    toolCallID = try container.decode(ToolCallID.self, forKey: .toolCallID)
    sessionID = try container.decode(String.self, forKey: .sessionID)
    prompt = try container.decode(String.self, forKey: .prompt)
    tools = try container.decodeIfPresent([String].self, forKey: .tools) ?? []
  }

  private enum CodingKeys: String, CodingKey {
    case toolCallID = "tool_call_id"
    case sessionID = "session_id"
    case prompt
    case tools
  }
}

public struct ChildSessionEnd: Codable, Sendable, Equatable {
  public var sessionID: String
  public var status: ToolCallStatus
  public var answer: String?

  public init(sessionID: String, status: ToolCallStatus, answer: String? = nil) {
    self.sessionID = sessionID
    self.status = status
    self.answer = answer
  }

  private enum CodingKeys: String, CodingKey {
    case sessionID = "session_id"
    case status
    case answer
  }
}

public struct ChildSessionWaiting: Codable, Sendable, Equatable {
  public var sessionID: String
  public var waiting: Bool

  public init(sessionID: String, waiting: Bool) {
    self.sessionID = sessionID
    self.waiting = waiting
  }

  private enum CodingKeys: String, CodingKey {
    case sessionID = "session_id"
    case waiting
  }
}

public struct PermissionOption: Codable, Sendable, Equatable, Identifiable {
  public enum Kind: String, Codable, Sendable {
    case allow
    case allowAlways = "allow_always"
    case deny
    case unknown

    public init(from decoder: any Decoder) throws {
      let raw = try decoder.singleValueContainer().decode(String.self)
      self = Self(rawValue: raw) ?? .unknown
    }
  }

  public var id: PermissionOptionID
  public var label: String
  public var kind: Kind

  public init(id: PermissionOptionID, label: String, kind: Kind) {
    self.id = id
    self.label = label
    self.kind = kind
  }

  private enum CodingKeys: String, CodingKey {
    case id
    case label
    case kind
  }
}

public struct PermissionResolved: Codable, Sendable, Equatable {
  public enum Resolution: String, Codable, Sendable {
    case withdrawn
    case answeredElsewhere = "answered_elsewhere"
    case turnEnded = "turn_ended"
    case unknown

    public init(from decoder: any Decoder) throws {
      let raw = try decoder.singleValueContainer().decode(String.self)
      self = Self(rawValue: raw) ?? .unknown
    }
  }

  public var requestID: PermissionRequestID
  public var resolution: Resolution

  public init(requestID: PermissionRequestID, resolution: Resolution) {
    self.requestID = requestID
    self.resolution = resolution
  }

  private enum CodingKeys: String, CodingKey {
    case requestID = "request_id"
    case resolution
  }
}

public enum ActionReversibility: String, Codable, Sendable {
  case read
  case reversibleContained = "reversible_contained"
  case reversibleWide = "reversible_wide"
  case hardToReverse = "hard_to_reverse"
  case never
  case unknown

  public init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }

  /// A short badge label for the approval card. The class says how hard the
  /// action is to undo, so the person approves the least-reversible step.
  public var badgeLabel: String? {
    switch self {
    case .read:
      String(
        localized: "Reads", bundle: .module, comment: "Reversibility badge: a read-only action.")
    case .reversibleContained:
      String(
        localized: "Reversible", bundle: .module,
        comment: "Reversibility badge: a reversible action contained to the workspace.")
    case .reversibleWide:
      String(
        localized: "Wide effect", bundle: .module,
        comment: "Reversibility badge: a reversible action that reaches beyond the workspace.")
    case .hardToReverse:
      String(
        localized: "Hard to undo", bundle: .module,
        comment: "Reversibility badge: an action that is hard to reverse, like a delete.")
    case .never:
      String(
        localized: "Not allowed", bundle: .module,
        comment: "Reversibility badge: an action the agent is never allowed to take.")
    case .unknown:
      nil
    }
  }
}

public enum AnchorKind: String, Codable, Sendable {
  case browserAction = "browser_action"
  case sendOrPay = "send_or_pay"
  case calendarHold = "calendar_hold"
  case unknown

  public init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

public struct AnchorField: Codable, Sendable, Equatable {
  public var label: String
  public var value: String
}

public struct ApprovalAnchor: Codable, Sendable, Equatable {
  public var kind: AnchorKind
  public var summary: String
  public var fields: [AnchorField]?
  public var body: String?
  public var tentative: Bool?
}

public struct PermissionRequest: Codable, Sendable, Equatable {
  public var requestID: PermissionRequestID
  public var toolCallID: ToolCallID?
  public var title: String
  public var detail: String?
  public var options: [PermissionOption]

  public var kind: String?
  public var patterns: [String]?
  public var alwaysScope: [String]?
  public var workingDirectory: String?
  public var agent: String?
  public var reversibility: ActionReversibility?
  public var anchor: ApprovalAnchor?

  public init(
    requestID: PermissionRequestID,
    toolCallID: ToolCallID? = nil,
    title: String,
    detail: String? = nil,
    options: [PermissionOption],
    kind: String? = nil,
    patterns: [String]? = nil,
    alwaysScope: [String]? = nil,
    workingDirectory: String? = nil,
    agent: String? = nil,
    reversibility: ActionReversibility? = nil,
    anchor: ApprovalAnchor? = nil
  ) {
    self.requestID = requestID
    self.toolCallID = toolCallID
    self.title = title
    self.detail = detail
    self.options = options
    self.kind = kind
    self.patterns = patterns
    self.alwaysScope = alwaysScope
    self.workingDirectory = workingDirectory
    self.agent = agent
    self.reversibility = reversibility
    self.anchor = anchor
  }

  private enum CodingKeys: String, CodingKey {
    case requestID = "request_id"
    case toolCallID = "tool_call_id"
    case title
    case detail
    case options
    case kind
    case patterns
    case alwaysScope = "always_scope"
    case workingDirectory = "working_directory"
    case agent
    case reversibility
    case anchor
  }
}

public enum ErrorCode: String, Codable, Sendable {
  case network
  case auth
  case server
  case decode
  case cancelled
  case rateLimited = "rate_limited"
  case unknown

  public init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

public struct SessionError: Codable, Sendable, Equatable {
  public var code: ErrorCode
  public var message: String
  public var underlying: String?
  public var messageID: MessageID?
  public var retryAfter: Int?
  public var messageKey: ErrorReason?
  public var messageArgs: [String: String]?

  public init(
    code: ErrorCode,
    message: String,
    underlying: String? = nil,
    messageID: MessageID? = nil,
    retryAfter: Int? = nil,
    messageKey: ErrorReason? = nil,
    messageArgs: [String: String]? = nil
  ) {
    self.code = code
    self.message = message
    self.underlying = underlying
    self.messageID = messageID
    self.retryAfter = retryAfter
    self.messageKey = messageKey
    self.messageArgs = messageArgs
  }

  private enum CodingKeys: String, CodingKey {
    case code
    case message
    case underlying
    case messageID = "message_id"
    case retryAfter = "retry_after"
    case messageKey = "message_key"
    case messageArgs = "message_args"
  }

  public init(from decoder: any Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    code = try container.decodeIfPresent(ErrorCode.self, forKey: .code) ?? .unknown
    message = try container.decode(String.self, forKey: .message)
    underlying = try container.decodeIfPresent(String.self, forKey: .underlying)
    messageID = try container.decodeIfPresent(MessageID.self, forKey: .messageID)
    retryAfter = try container.decodeIfPresent(Int.self, forKey: .retryAfter)
    messageKey = try container.decodeIfPresent(ErrorReason.self, forKey: .messageKey)
    messageArgs = try container.decodeIfPresent([String: String].self, forKey: .messageArgs)
  }
}

public enum ErrorReason: String, Codable, Sendable, Equatable {
  case invalidBaseURL = "invalid_base_url"
  case apiKeyRejected = "api_key_rejected"
  case noChatEndpoint = "no_chat_endpoint"
  case serverErrorStatus = "server_error_status"
  case modelSlowToRespond = "model_slow_to_respond"
  case connectionDropped = "connection_dropped"
  case transportSecurityBlocked = "transport_security_blocked"
  case serverUnreachable = "server_unreachable"
  case notAChatStream = "not_a_chat_stream"
  case frameTooLarge = "frame_too_large"
  case noNetworkPath = "no_network_path"
  case cleartextToPublicHost = "cleartext_to_public_host"
  case ambiguousHostLiteral = "ambiguous_host_literal"
  case agentRefused = "agent_refused"
  case agentUnknownHost = "agent_unknown_host"
  case agentTimedOut = "agent_timed_out"
  case agentNoNetwork = "agent_no_network"
  case protocolHubBehind = "protocol_hub_behind"
  case protocolHubUnknownVersion = "protocol_hub_unknown_version"
  case protocolClientBehind = "protocol_client_behind"
  case rateLimited = "rate_limited"
  case rateLimitedUntil = "rate_limited_until"
  case turnCutOff = "turn_cut_off"
  case turnNeverStarted = "turn_never_started"
  case streamUnreadable = "stream_unreadable"
  case onDeviceInterrupted = "on_device_interrupted"
  case onDeviceUnavailable = "on_device_unavailable"
  case noServer = "no_server"
  case onDeviceNotDownloaded = "on_device_not_downloaded"
  case onDeviceTooLong = "on_device_too_long"
  case agentReportedError = "agent_reported_error"
  case agentServerReportedError = "agent_server_reported_error"
  case cloudModelReportedError = "cloud_model_reported_error"
  case agentAnsweredWithoutSession = "agent_answered_without_session"
  case serverFailedUnclassified = "server_failed_unclassified"
  case cloudFailedUnclassified = "cloud_failed_unclassified"
  case agentFailedUnclassified = "agent_failed_unclassified"
  case serverSaid = "server_said"
  case seatRequired = "seat_required"
  case serverAnswerUnreadable = "server_answer_unreadable"
  case armedTailStopped = "armed_tail_stopped"
  case answerGone = "answer_gone"
  case upstreamRetrying = "upstream_retrying"
  case agentSendFailed = "agent_send_failed"
  case agentAnswerFailed = "agent_answer_failed"
  case agentMissingBackend = "agent_missing_backend"
  case recordWriteRefused = "record_write_refused"
  case sshUnreachable = "ssh_unreachable"
  case sshKeyRejected = "ssh_key_rejected"
  case sshHostKeyChanged = "ssh_host_key_changed"
  case piLaunchFailed = "pi_launch_failed"
  case sshConnectionDropped = "ssh_connection_dropped"
  case noModelKnown = "no_model_known"
  case connectorOff = "connector_off"
  case unknown

  public init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = ErrorReason(rawValue: raw) ?? .unknown
  }
}

public struct Done: Codable, Sendable, Equatable {
  public init() {}
}

public struct TurnAccepted: Codable, Sendable, Equatable {
  public var model: String?

  public init(model: String? = nil) {
    self.model = model
  }
}

public struct AgentBoundary: Codable, Sendable, Equatable {
  public var armed: Bool
  public var harness: String?
  public var host: String?
  public var workspace: String?
  public var sessionId: String?
  public var seededFromTranscript: Bool

  public init(
    armed: Bool,
    harness: String? = nil,
    host: String? = nil,
    workspace: String? = nil,
    sessionId: String? = nil,
    seededFromTranscript: Bool = false
  ) {
    self.armed = armed
    self.harness = harness
    self.host = host
    self.workspace = workspace
    self.sessionId = sessionId
    self.seededFromTranscript = seededFromTranscript
  }

  private enum CodingKeys: String, CodingKey {
    case armed
    case harness
    case host
    case workspace
    case sessionId = "session_id"
    case seededFromTranscript = "seeded_from_transcript"
  }
}

public struct UnrecognizedEvent: Codable, Sendable, Equatable {
  public var type: String
  public var raw: [String: JSONValue]

  public init(type: String, raw: [String: JSONValue]? = nil) {
    self.type = type
    self.raw = raw ?? ["type": .string(type)]
  }
}

public enum QueueReason: String, Codable, Sendable {
  case rateLimit = "rate_limit"
  case contextLimit = "context_limit"
  case followUp = "follow_up"
  case unknown

  public init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

public enum QueueOutcome: String, Codable, Sendable {
  case sent
  case cancelled
  case failed
  case delivered
  case unknown

  public init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

public struct PromptQueued: Codable, Sendable, Equatable {
  public var queueID: QueueID
  public var text: String
  public var reason: QueueReason
  public var notBefore: Int?

  public init(queueID: QueueID, text: String, reason: QueueReason, notBefore: Int? = nil) {
    self.queueID = queueID
    self.text = text
    self.reason = reason
    self.notBefore = notBefore
  }

  private enum CodingKeys: String, CodingKey {
    case queueID = "queue_id"
    case text
    case reason
    case notBefore = "not_before"
  }
}

public struct PromptDequeued: Codable, Sendable, Equatable {
  public var queueID: QueueID
  public var outcome: QueueOutcome

  public init(queueID: QueueID, outcome: QueueOutcome) {
    self.queueID = queueID
    self.outcome = outcome
  }

  private enum CodingKeys: String, CodingKey {
    case queueID = "queue_id"
    case outcome
  }
}

public struct SnapshotFile: Codable, Sendable, Equatable {
  public var path: String
  public var bytes: UInt64
  public var truncated: Bool

  public init(path: String, bytes: UInt64, truncated: Bool = false) {
    self.path = path
    self.bytes = bytes
    self.truncated = truncated
  }
}

public enum SnapshotLimit: String, Codable, Sendable, Equatable {
  case none
  case bytes
  case files
  case binary
  case excluded
  case unknown

  public init(from decoder: Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = SnapshotLimit(rawValue: raw) ?? .unknown
  }
}

public enum VerdictKind: String, Codable, Sendable {
  case accept
  case reject
  case corrected
  case unknown

  public init(from decoder: any Decoder) throws {
    let raw = try decoder.singleValueContainer().decode(String.self)
    self = Self(rawValue: raw) ?? .unknown
  }
}

public struct Verdict: Codable, Sendable, Equatable {
  public var messageID: MessageID
  public var toolCallID: String?
  public var verdict: VerdictKind
  public var correction: String?
  public var prompt: String?
  public var approver: String?
  public var model: String?
  public var route: String?
  public var sources: [String]

  private enum CodingKeys: String, CodingKey {
    case messageID = "message_id"
    case toolCallID = "tool_call_id"
    case verdict
    case correction
    case prompt
    case approver
    case model
    case route
    case sources
  }

  public init(
    messageID: MessageID,
    toolCallID: String? = nil,
    verdict: VerdictKind,
    correction: String? = nil,
    prompt: String? = nil,
    approver: String? = nil,
    model: String? = nil,
    route: String? = nil,
    sources: [String] = []
  ) {
    self.messageID = messageID
    self.toolCallID = toolCallID
    self.verdict = verdict
    self.correction = correction
    self.prompt = prompt
    self.approver = approver
    self.model = model
    self.route = route
    self.sources = sources
  }

  public init(from decoder: any Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    messageID = try container.decode(MessageID.self, forKey: .messageID)
    toolCallID = try container.decodeIfPresent(String.self, forKey: .toolCallID)
    verdict = try container.decode(VerdictKind.self, forKey: .verdict)
    correction = try container.decodeIfPresent(String.self, forKey: .correction)
    prompt = try container.decodeIfPresent(String.self, forKey: .prompt)
    approver = try container.decodeIfPresent(String.self, forKey: .approver)
    model = try container.decodeIfPresent(String.self, forKey: .model)
    route = try container.decodeIfPresent(String.self, forKey: .route)
    sources = try container.decodeIfPresent([String].self, forKey: .sources) ?? []
  }

  public func encode(to encoder: any Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    try container.encode(messageID, forKey: .messageID)
    try container.encodeIfPresent(toolCallID, forKey: .toolCallID)
    try container.encode(verdict, forKey: .verdict)
    try container.encodeIfPresent(correction, forKey: .correction)
    try container.encodeIfPresent(prompt, forKey: .prompt)
    try container.encodeIfPresent(approver, forKey: .approver)
    try container.encodeIfPresent(model, forKey: .model)
    try container.encodeIfPresent(route, forKey: .route)
    if !sources.isEmpty { try container.encode(sources, forKey: .sources) }
  }
}

public struct CardEdit: Codable, Sendable, Equatable {
  public var cardID: String
  public var item: Int
  public var value: String

  public init(cardID: String, item: Int, value: String) {
    self.cardID = cardID
    self.item = item
    self.value = value
  }

  private enum CodingKeys: String, CodingKey {
    case cardID = "card_id"
    case item
    case value
  }
}

public struct HunkReverted: Codable, Sendable, Equatable {
  public var path: String
  public var header: String

  public init(path: String, header: String) {
    self.path = path
    self.header = header
  }

  private enum CodingKeys: String, CodingKey {
    case path
    case header
  }
}

public struct ContextSnapshot: Codable, Sendable, Equatable {
  public var messageID: MessageID
  public var mention: String
  public var root: String?
  public var text: String
  public var files: [SnapshotFile]
  public var limit: SnapshotLimit
  public var access: AccessLabel?

  private enum CodingKeys: String, CodingKey {
    case messageID = "message_id"
    case mention
    case root
    case text
    case files
    case limit
    case access
  }

  public init(
    messageID: MessageID,
    mention: String,
    root: String? = nil,
    text: String,
    files: [SnapshotFile] = [],
    limit: SnapshotLimit = .none,
    access: AccessLabel? = nil
  ) {
    self.messageID = messageID
    self.mention = mention
    self.root = root
    self.text = text
    self.files = files
    self.limit = limit
    self.access = access
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    messageID = try container.decode(MessageID.self, forKey: .messageID)
    mention = try container.decode(String.self, forKey: .mention)
    root = try container.decodeIfPresent(String.self, forKey: .root)
    text = try container.decode(String.self, forKey: .text)
    files = try container.decodeIfPresent([SnapshotFile].self, forKey: .files) ?? []
    limit = try container.decodeIfPresent(SnapshotLimit.self, forKey: .limit) ?? .none
    access = container.decodeAccess(forKey: .access)
  }

  public func encode(to encoder: Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    try container.encode(messageID, forKey: .messageID)
    try container.encode(mention, forKey: .mention)
    try container.encodeIfPresent(root, forKey: .root)
    try container.encode(text, forKey: .text)
    try container.encode(files, forKey: .files)
    if limit != .none {
      try container.encode(limit, forKey: .limit)
    }
    try container.encodeIfPresent(access, forKey: .access)
  }
}

public enum SessionEvent: Sendable, Equatable {
  case messageStart(MessageStart)
  case messageDelta(MessageDelta)
  case messageEnd(MessageEnd)
  case toolCallStart(ToolCallStart)
  case toolCallUpdate(ToolCallUpdate)
  case toolCallOutput(ToolCallOutput)
  case toolCallEnd(ToolCallEnd)
  case childSessionStart(ChildSessionStart)
  case childSessionEnd(ChildSessionEnd)
  case childSessionWaiting(ChildSessionWaiting)
  case permissionRequest(PermissionRequest)
  case permissionResolved(PermissionResolved)
  case error(SessionError)
  case done(Done)
  case agentBoundary(AgentBoundary)
  case promptQueued(PromptQueued)
  case promptDequeued(PromptDequeued)
  case turnAccepted(TurnAccepted)
  case contextSnapshot(ContextSnapshot)
  case verdict(Verdict)
  case cardEdit(CardEdit)
  case hunkReverted(HunkReverted)
  case unrecognized(UnrecognizedEvent)
}

extension SessionEvent: Codable {
  private enum TypeCodingKeys: String, CodingKey {
    case type
  }

  public static let messageEndTypeTag = "message_end"
  public static let streamedTypeTags: Set<String> = [
    "message_delta", "tool_call_update", "tool_call_output",
  ]

  public static func touchConversation(_ events: [SessionEvent]) -> Bool {
    events.contains { !streamedTypeTags.contains($0.typeTag) }
  }

  public var typeTag: String {
    switch self {
    case .messageStart: "message_start"
    case .messageDelta: "message_delta"
    case .messageEnd: SessionEvent.messageEndTypeTag
    case .toolCallStart: "tool_call_start"
    case .toolCallUpdate: "tool_call_update"
    case .toolCallOutput: "tool_call_output"
    case .toolCallEnd: "tool_call_end"
    case .childSessionStart: "child_session_start"
    case .childSessionEnd: "child_session_end"
    case .childSessionWaiting: "child_session_waiting"
    case .permissionRequest: "permission_request"
    case .permissionResolved: "permission_resolved"
    case .error: "error"
    case .done: "done"
    case .agentBoundary: "agent_boundary"
    case .promptQueued: "prompt_queued"
    case .promptDequeued: "prompt_dequeued"
    case .turnAccepted: "turn_accepted"
    case .contextSnapshot: "context_snapshot"
    case .verdict: "verdict"
    case .cardEdit: "card_edit"
    case .hunkReverted: "hunk_reverted"
    case .unrecognized(let payload): payload.type
    }
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: TypeCodingKeys.self)
    let type = try container.decode(String.self, forKey: .type)
    switch type {
    case "message_start": self = .messageStart(try MessageStart(from: decoder))
    case "message_delta": self = .messageDelta(try MessageDelta(from: decoder))
    case "message_end": self = .messageEnd(try MessageEnd(from: decoder))
    case "tool_call_start": self = .toolCallStart(try ToolCallStart(from: decoder))
    case "tool_call_update": self = .toolCallUpdate(try ToolCallUpdate(from: decoder))
    case "tool_call_output": self = .toolCallOutput(try ToolCallOutput(from: decoder))
    case "tool_call_end": self = .toolCallEnd(try ToolCallEnd(from: decoder))
    case "child_session_start": self = .childSessionStart(try ChildSessionStart(from: decoder))
    case "child_session_end": self = .childSessionEnd(try ChildSessionEnd(from: decoder))
    case "child_session_waiting":
      self = .childSessionWaiting(try ChildSessionWaiting(from: decoder))
    case "permission_request": self = .permissionRequest(try PermissionRequest(from: decoder))
    case "permission_resolved": self = .permissionResolved(try PermissionResolved(from: decoder))
    case "error": self = .error(try SessionError(from: decoder))
    case "done": self = .done(Done())
    case "agent_boundary": self = .agentBoundary(try AgentBoundary(from: decoder))
    case "prompt_queued": self = .promptQueued(try PromptQueued(from: decoder))
    case "prompt_dequeued": self = .promptDequeued(try PromptDequeued(from: decoder))
    case "turn_accepted": self = .turnAccepted(try TurnAccepted(from: decoder))
    case "context_snapshot": self = .contextSnapshot(try ContextSnapshot(from: decoder))
    case "verdict": self = .verdict(try Verdict(from: decoder))
    case "card_edit": self = .cardEdit(try CardEdit(from: decoder))
    case "hunk_reverted": self = .hunkReverted(try HunkReverted(from: decoder))
    default:
      self = .unrecognized(
        UnrecognizedEvent(
          type: type,
          raw: try [String: JSONValue](from: decoder)
        ))
    }
  }

  public func encode(to encoder: Encoder) throws {
    if case .unrecognized(let payload) = self {
      try payload.raw.encode(to: encoder)
      return
    }
    var container = encoder.container(keyedBy: TypeCodingKeys.self)
    try container.encode(typeTag, forKey: .type)
    switch self {
    case .messageStart(let payload): try payload.encode(to: encoder)
    case .messageDelta(let payload): try payload.encode(to: encoder)
    case .messageEnd(let payload): try payload.encode(to: encoder)
    case .toolCallStart(let payload): try payload.encode(to: encoder)
    case .toolCallUpdate(let payload): try payload.encode(to: encoder)
    case .toolCallOutput(let payload): try payload.encode(to: encoder)
    case .toolCallEnd(let payload): try payload.encode(to: encoder)
    case .childSessionStart(let payload): try payload.encode(to: encoder)
    case .childSessionEnd(let payload): try payload.encode(to: encoder)
    case .childSessionWaiting(let payload): try payload.encode(to: encoder)
    case .permissionRequest(let payload): try payload.encode(to: encoder)
    case .permissionResolved(let payload): try payload.encode(to: encoder)
    case .error(let payload): try payload.encode(to: encoder)
    case .agentBoundary(let payload): try payload.encode(to: encoder)
    case .promptQueued(let payload): try payload.encode(to: encoder)
    case .promptDequeued(let payload): try payload.encode(to: encoder)
    case .turnAccepted(let payload): try payload.encode(to: encoder)
    case .contextSnapshot(let payload): try payload.encode(to: encoder)
    case .verdict(let payload): try payload.encode(to: encoder)
    case .cardEdit(let payload): try payload.encode(to: encoder)
    case .hunkReverted(let payload): try payload.encode(to: encoder)
    case .done: break
    case .unrecognized: break
    }
  }
}
