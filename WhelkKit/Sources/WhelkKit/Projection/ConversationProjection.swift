import Foundation

public protocol Projector: Sendable {
  func reduce(_ records: [EventRecord]) throws -> TranscriptState

  func makeResumableFold() -> (any ResumableFold)?
}

public struct ForkRefused: Error, Sendable {
  public init() {}
}

public protocol ResumableFold: AnyObject {
  func apply(_ rows: [FoldRow]) throws -> TranscriptState
}

public struct LogDecodeError: Error, Equatable {
  public let detail: String
  public init(detail: String) {
    self.detail = detail
  }
}

extension Projector {
  public func makeResumableFold() -> (any ResumableFold)? { nil }
}

struct SwiftProjector: Projector {
  init() {}

  func reduce(_ records: [EventRecord]) throws -> TranscriptState {
    ConversationProjection.reduce(
      records.map(\.event),
      at: records.map { Int64(($0.timestamp.timeIntervalSince1970 * 1000).rounded()) }
    )
  }
}

public struct TranscriptState: Sendable, Equatable, Decodable {
  private enum CodingKeys: String, CodingKey {
    case messages
    case boundaries
    case turnError = "turn_error"
    case pendingPermission = "pending_permission"
    case queuedPrompts = "queued_prompts"
    case phase
    case councils
  }
  public var messages: [TranscriptMessage] = []
  public var boundaries: [TranscriptBoundary] = []
  public var turnError: SessionError?
  public var pendingPermission: PermissionRequest?
  /// The one canonical turn phase, derived by the core fold. Read this in
  /// place of the hand-written idle predicate.
  public var phase: SessionPhase = .idle
  /// A live turn, streaming or parked on a card. Derived from phase and the
  /// open message; the wire no longer carries a separate is_streaming flag.
  public var isStreaming: Bool {
    switch phase {
    case .streaming: return true
    case .awaitingApproval:
      return messages.last.map { $0.role == .assistant } ?? false
    default: return false
    }
  }
  /// A turn the agent still owns: streaming, parked on a card, or accepted and
  /// waiting for the first token. Read this in place of the old turnState
  /// running predicate.
  public var turnRunning: Bool {
    if isStreaming { return true }
    if case .accepted = phase { return true }
    return false
  }
  /// How the last parked question stopped being parked, when the server
  /// said: answered on another device, withdrawn, or the turn ended. Not in
  /// the wire fold, so a state decoded from the core carries none.
  public var lastPermissionResolution: PermissionResolved?
  public var queuedPrompts: [QueuedPrompt] = []
  /// The councils the fold has opened: each holds the seats, the opinion
  /// column per server, the anonymized rankings and the chairman synthesis.
  public var councils: [CouncilView] = []
  public var totalUsage: TokenUsage {
    var prompt = 0
    var completion = 0
    for message in messages {
      prompt = addingTokens(prompt, message.usage?.promptTokens ?? 0)
      completion = addingTokens(completion, message.usage?.completionTokens ?? 0)
    }
    return TokenUsage(
      promptTokens: prompt,
      completionTokens: completion,
      totalTokens: addingTokens(prompt, completion)
    )
  }

  public init() {}

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    messages = try container.decodeIfPresent([TranscriptMessage].self, forKey: .messages) ?? []
    boundaries = try container.decodeIfPresent([TranscriptBoundary].self, forKey: .boundaries) ?? []
    turnError = try container.decodeIfPresent(SessionError.self, forKey: .turnError)
    pendingPermission = try container.decodeIfPresent(
      PermissionRequest.self, forKey: .pendingPermission
    )
    queuedPrompts = try container.decodeIfPresent([QueuedPrompt].self, forKey: .queuedPrompts) ?? []
    phase = try container.decodeIfPresent(SessionPhase.self, forKey: .phase) ?? .idle
    councils = try container.decodeIfPresent([CouncilView].self, forKey: .councils) ?? []
  }
}

public struct CouncilSeat: Sendable, Equatable, Decodable {
  public var server: String
  public var model: String
  public var exposure: String?
}

public struct CouncilColumn: Sendable, Equatable, Decodable {
  private enum CodingKeys: String, CodingKey {
    case server
    case messageID = "message_id"
  }
  public var server: String
  public var messageID: MessageID
}

public struct CouncilRanking: Sendable, Equatable, Decodable {
  public var ranker: String
  public var ranked: [String]
}

public struct CouncilView: Sendable, Equatable, Decodable, Identifiable {
  private enum CodingKeys: String, CodingKey {
    case councilID = "council_id"
    case seats, chairman, opinions, rankings, synthesis, reviewed, done
  }
  public var councilID: String
  public var seats: [CouncilSeat] = []
  public var chairman: String?
  public var opinions: [CouncilColumn] = []
  public var rankings: [CouncilRanking] = []
  public var synthesis: MessageID?
  public var reviewed: Bool = false
  public var done: Bool = false
  public var id: String { councilID }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    councilID = try container.decode(String.self, forKey: .councilID)
    seats = try container.decodeIfPresent([CouncilSeat].self, forKey: .seats) ?? []
    chairman = try container.decodeIfPresent(String.self, forKey: .chairman)
    opinions = try container.decodeIfPresent([CouncilColumn].self, forKey: .opinions) ?? []
    rankings = try container.decodeIfPresent([CouncilRanking].self, forKey: .rankings) ?? []
    synthesis = try container.decodeIfPresent(MessageID.self, forKey: .synthesis)
    reviewed = try container.decodeIfPresent(Bool.self, forKey: .reviewed) ?? false
    done = try container.decodeIfPresent(Bool.self, forKey: .done) ?? false
  }
}

public struct QueuedPrompt: Sendable, Equatable, Decodable, Identifiable {
  public enum State: String, Sendable, Equatable, Decodable {
    case queued, delivered, failed
  }

  private enum CodingKeys: String, CodingKey {
    case id, text, reason, state
    case notBefore = "not_before"
  }
  public var id: QueueID
  public var text: String
  public var reason: QueueReason
  public var notBefore: Int?
  public var state: State

  public init(
    id: QueueID, text: String, reason: QueueReason, notBefore: Int?, state: State = .queued
  ) {
    self.id = id
    self.text = text
    self.reason = reason
    self.notBefore = notBefore
    self.state = state
  }

  public var isFollowUp: Bool { reason == .followUp }

  public var readyAt: Date? {
    notBefore.map { Date(timeIntervalSince1970: TimeInterval($0)) }
  }
}

public struct TranscriptBoundary: Sendable, Equatable, Decodable {
  private enum CodingKeys: String, CodingKey {
    case armed, harness, host, workspace
    case sessionId = "session_id"
    case seededFromTranscript = "seeded_from_transcript"
    case afterMessageCount = "after_message_count"
  }
  public var armed: Bool
  public var harness: String?
  public var host: String?
  public var workspace: String?
  public var sessionId: String?
  public var seededFromTranscript: Bool
  public var afterMessageCount: Int

  public init(
    armed: Bool,
    harness: String? = nil,
    host: String? = nil,
    workspace: String? = nil,
    sessionId: String? = nil,
    seededFromTranscript: Bool = false,
    afterMessageCount: Int
  ) {
    self.armed = armed
    self.harness = harness
    self.host = host
    self.workspace = workspace
    self.sessionId = sessionId
    self.seededFromTranscript = seededFromTranscript
    self.afterMessageCount = afterMessageCount
  }
}

public struct SegmentAppend: Sendable, Equatable, Decodable {
  public var message: Int
  public var extend: String
  public var segments: [TranscriptMessage.Segment]

  public func apply(to target: inout TranscriptMessage) {
    if !extend.isEmpty, let last = target.segments.indices.last {
      switch target.segments[last] {
      case .text(let text): target.segments[last] = .text(text + extend)
      case .reasoning(let text): target.segments[last] = .reasoning(text + extend)
      case .toolCall: break
      }
    }
    target.segments.append(contentsOf: segments)
  }
}

public struct TranscriptMessage: Sendable, Equatable, Identifiable, Decodable {
  public enum Segment: Sendable, Equatable, Decodable {
    case text(String)
    case reasoning(String)
    case toolCall(ToolCallView)

    private enum CodingKeys: String, CodingKey {
      case text = "Text"
      case reasoning = "Reasoning"
      case toolCall = "ToolCall"
    }
    public init(from decoder: Decoder) throws {
      let container = try decoder.container(keyedBy: CodingKeys.self)
      if let value = try container.decodeIfPresent(String.self, forKey: .text) {
        self = .text(value)
      } else if let value = try container.decodeIfPresent(String.self, forKey: .reasoning) {
        self = .reasoning(value)
      } else if let value = try container.decodeIfPresent(ToolCallView.self, forKey: .toolCall) {
        self = .toolCall(value)
      } else {
        throw DecodingError.dataCorrupted(
          .init(
            codingPath: decoder.codingPath,
            debugDescription: "unrecognized Segment"
          ))
      }
    }
  }

  public struct ToolCallView: Sendable, Equatable, Identifiable, Decodable {
    public var id: ToolCallID
    public var name: String
    public var arguments: String = ""
    public var status: ToolCallStatus?
    public var result: String?
    public var parts: [ToolResultPart] = []
    public var modelView: ModelView?
    public var source: ToolSource?
    public var liveOutput: String = ""
    public var children: [ChildSessionView] = []

    public init(from decoder: Decoder) throws {
      let container = try decoder.container(keyedBy: CodingKeys.self)
      id = try container.decode(ToolCallID.self, forKey: .id)
      name = try container.decode(String.self, forKey: .name)
      arguments = try container.decodeIfPresent(String.self, forKey: .arguments) ?? ""
      status = try container.decodeIfPresent(ToolCallStatus.self, forKey: .status)
      result = try container.decodeIfPresent(String.self, forKey: .result)
      parts = try container.decodeIfPresent([ToolResultPart].self, forKey: .parts) ?? []
      modelView = try container.decodeIfPresent(ModelView.self, forKey: .modelView)
      source = try container.decodeIfPresent(ToolSource.self, forKey: .source)
      liveOutput = try container.decodeIfPresent(String.self, forKey: .liveOutput) ?? ""
      children = try container.decodeIfPresent([ChildSessionView].self, forKey: .children) ?? []
    }

    public init(
      id: ToolCallID,
      name: String,
      arguments: String = "",
      status: ToolCallStatus? = nil,
      result: String? = nil,
      parts: [ToolResultPart] = [],
      modelView: ModelView? = nil,
      source: ToolSource? = nil,
      liveOutput: String = "",
      children: [ChildSessionView] = []
    ) {
      self.id = id
      self.name = name
      self.arguments = arguments
      self.status = status
      self.result = result
      self.parts = parts
      self.modelView = modelView
      self.source = source
      self.liveOutput = liveOutput
      self.children = children
    }

    private enum CodingKeys: String, CodingKey {
      case id, name, arguments, status, result, parts, source, children
      case liveOutput = "live_output"
      case modelView = "model_view"
    }
  }

  public struct ChildSessionView: Sendable, Equatable, Identifiable, Decodable {
    public var sessionID: String
    public var prompt: String
    public var tools: [String] = []
    public var status: ToolCallStatus?
    public var answer: String?
    public var waiting: Bool = false

    public var id: String { sessionID }

    public init(
      sessionID: String,
      prompt: String,
      tools: [String] = [],
      status: ToolCallStatus? = nil,
      answer: String? = nil,
      waiting: Bool = false
    ) {
      self.sessionID = sessionID
      self.prompt = prompt
      self.tools = tools
      self.status = status
      self.answer = answer
      self.waiting = waiting
    }

    public init(from decoder: Decoder) throws {
      let container = try decoder.container(keyedBy: CodingKeys.self)
      sessionID = try container.decode(String.self, forKey: .sessionID)
      prompt = try container.decode(String.self, forKey: .prompt)
      tools = try container.decodeIfPresent([String].self, forKey: .tools) ?? []
      status = try container.decodeIfPresent(ToolCallStatus.self, forKey: .status)
      answer = try container.decodeIfPresent(String.self, forKey: .answer)
      waiting = try container.decodeIfPresent(Bool.self, forKey: .waiting) ?? false
    }

    private enum CodingKeys: String, CodingKey {
      case sessionID = "session_id"
      case prompt, tools, status, answer, waiting
    }
  }

  private enum CodingKeys: String, CodingKey {
    case id, role, model, server, supersedes, segments
    case stopReason = "stop_reason"
    case usage, error
    case startedAtMs = "started_at_ms"
    case firstDeltaAtMs = "first_delta_at_ms"
    case endedAtMs = "ended_at_ms"
    case outputTokens = "output_tokens"
    case mentions
  }

  public var id: MessageID
  public var role: Role
  public var model: String?
  public var server: String?
  public var supersedes: MessageID?
  public var segments: [Segment] = []
  public var stopReason: StopReason?
  public var usage: TokenUsage?
  public var error: SessionError?
  public var startedAtMs: Int64?
  public var firstDeltaAtMs: Int64?
  public var endedAtMs: Int64?
  public var outputTokens: UInt32?

  public var startedAt: Date? {
    startedAtMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
  }

  public var firstDeltaAt: Date? {
    firstDeltaAtMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
  }

  public var endedAt: Date? {
    endedAtMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
  }

  public var mentions: [ContextSnapshot] = []

  public init(
    id: MessageID,
    role: Role,
    model: String? = nil,
    server: String? = nil,
    supersedes: MessageID? = nil,
    segments: [Segment] = [],
    stopReason: StopReason? = nil,
    usage: TokenUsage? = nil,
    error: SessionError? = nil,
    startedAtMs: Int64? = nil,
    firstDeltaAtMs: Int64? = nil,
    endedAtMs: Int64? = nil,
    outputTokens: UInt32? = nil,
    mentions: [ContextSnapshot] = []
  ) {
    self.id = id
    self.role = role
    self.model = model
    self.server = server
    self.supersedes = supersedes
    self.segments = segments
    self.stopReason = stopReason
    self.usage = usage
    self.error = error
    self.startedAtMs = startedAtMs
    self.firstDeltaAtMs = firstDeltaAtMs
    self.endedAtMs = endedAtMs
    self.outputTokens = outputTokens
    self.mentions = mentions
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    id = try container.decode(MessageID.self, forKey: .id)
    role = try container.decode(Role.self, forKey: .role)
    model = try container.decodeIfPresent(String.self, forKey: .model)
    server = try container.decodeIfPresent(String.self, forKey: .server)
    supersedes = try container.decodeIfPresent(MessageID.self, forKey: .supersedes)
    segments = try container.decodeIfPresent([Segment].self, forKey: .segments) ?? []
    stopReason = try container.decodeIfPresent(StopReason.self, forKey: .stopReason)
    usage = try container.decodeIfPresent(TokenUsage.self, forKey: .usage)
    error = try container.decodeIfPresent(SessionError.self, forKey: .error)
    startedAtMs = try container.decodeIfPresent(Int64.self, forKey: .startedAtMs)
    firstDeltaAtMs = try container.decodeIfPresent(Int64.self, forKey: .firstDeltaAtMs)
    endedAtMs = try container.decodeIfPresent(Int64.self, forKey: .endedAtMs)
    outputTokens = try container.decodeIfPresent(UInt32.self, forKey: .outputTokens)
    mentions = try container.decodeIfPresent([ContextSnapshot].self, forKey: .mentions) ?? []
  }

  public var isStreaming: Bool { stopReason == nil && error == nil }

  public var text: String {
    segments.compactMap { segment in
      if case .text(let value) = segment { return value }
      return nil
    }.joined()
  }

  public var reasoningText: String {
    segments.compactMap { segment in
      if case .reasoning(let value) = segment { return value }
      return nil
    }.joined()
  }
}

public enum ConversationProjection {
  static func repairTerminalEvents(
    for state: TranscriptState,
    cutOff: String,
    noReply: String
  ) -> [SessionEvent] {
    var terminal: [SessionEvent] = []
    for message in state.messages where message.role == .assistant && message.isStreaming {
      terminal.append(
        .error(
          SessionError(
            code: .cancelled,
            message: cutOff,
            underlying: "process died mid-turn; log repaired at launch",
            messageID: message.id,
            messageKey: .turnCutOff
          )))
      terminal.append(.messageEnd(MessageEnd(messageID: message.id, stopReason: .error)))
    }
    if terminal.isEmpty, state.messages.last?.role == .user {
      terminal.append(
        .error(
          SessionError(
            code: .cancelled,
            message: noReply,
            underlying: "process died before the reply started; log repaired at launch",
            messageKey: .turnNeverStarted
          )))
    }
    terminal.append(.done(Done()))
    return terminal
  }

  public static func reduce(_ events: [SessionEvent]) -> TranscriptState {
    reduce(events, at: Array(repeating: nil, count: events.count))
  }

  public static func reduce(_ events: [SessionEvent], at timestamps: [Int64?]) -> TranscriptState {
    var state = TranscriptState()
    var turnState: TurnState = .idle
    var indexByMessage: [MessageID: Int] = [:]
    var messageByToolCall: [ToolCallID: MessageID] = [:]
    var toolCallByChild: [String: ToolCallID] = [:]
    var superseded: Set<MessageID> = []
    var pendingBoundaries: [(AgentBoundary, Int)] = []

    func withMessage(_ id: MessageID, _ mutate: (inout TranscriptMessage) -> Void) {
      guard let index = indexByMessage[id] else { return }
      mutate(&state.messages[index])
    }

    for (eventIndex, event) in events.enumerated() {
      let at = eventIndex < timestamps.count ? timestamps[eventIndex] : nil
      switch event {
      case .messageStart(let start):
        var message = TranscriptMessage(id: start.messageID, role: start.role)
        message.model = start.model
        message.server = start.server
        message.supersedes = start.supersedes
        message.startedAtMs = at
        if let old = start.supersedes {
          superseded.insert(old)
        }
        indexByMessage[start.messageID] = state.messages.count
        state.messages.append(message)
        if start.role == .assistant {
          turnState = .streaming
          state.turnError = nil
        }

      case .messageDelta(let delta):
        if let index = indexByMessage[delta.messageID],
          state.messages[index].role == .assistant
        {
          state.pendingPermission = nil
        }
        withMessage(delta.messageID) { message in
          if message.firstDeltaAtMs == nil {
            message.firstDeltaAtMs = at
          }
          if let tokens = delta.outputTokens {
            message.outputTokens = tokens
          }
          if case .text(let existing)? = message.segments.last, delta.channel == .text {
            message.segments[message.segments.count - 1] = .text(existing + delta.text)
          } else if case .reasoning(let existing)? = message.segments.last,
            delta.channel == .reasoning
          {
            message.segments[message.segments.count - 1] = .reasoning(existing + delta.text)
          } else {
            message.segments.append(
              delta.channel == .reasoning ? .reasoning(delta.text) : .text(delta.text)
            )
          }
        }

      case .messageEnd(let end):
        withMessage(end.messageID) { message in
          message.stopReason = end.stopReason
          message.usage = end.usage
          message.endedAtMs = at
        }

      case .toolCallStart(let start):
        state.pendingPermission = nil
        messageByToolCall[start.toolCallID] = start.messageID
        withMessage(start.messageID) { message in
          message.segments.append(
            .toolCall(
              TranscriptMessage.ToolCallView(
                id: start.toolCallID, name: start.name, source: start.source)
            ))
        }

      case .toolCallUpdate(let update):
        if let messageID = messageByToolCall[update.toolCallID] {
          withMessage(messageID) { message in
            mutateToolCall(update.toolCallID, in: &message) {
              $0.arguments += update.argumentsFragment
            }
          }
        }

      case .toolCallOutput(let output):
        if let messageID = messageByToolCall[output.toolCallID] {
          withMessage(messageID) { message in
            mutateToolCall(output.toolCallID, in: &message) {
              guard $0.status == nil else { return }
              $0.liveOutput = keepTail($0.liveOutput + output.text)
            }
          }
        }
        if state.pendingPermission?.toolCallID == output.toolCallID {
          state.pendingPermission = nil
        }

      case .toolCallEnd(let end):
        if let messageID = messageByToolCall[end.toolCallID] {
          withMessage(messageID) { message in
            mutateToolCall(end.toolCallID, in: &message) {
              $0.status = end.status
              $0.result = end.result
              $0.parts = end.parts ?? []
              $0.modelView = end.modelView
              if $0.result != nil || !$0.parts.isEmpty {
                $0.liveOutput = ""
              }
            }
          }
        }
        if state.pendingPermission?.toolCallID == end.toolCallID {
          state.pendingPermission = nil
        }

      case .childSessionStart(let start):
        toolCallByChild[start.sessionID] = start.toolCallID
        if let messageID = messageByToolCall[start.toolCallID] {
          withMessage(messageID) { message in
            mutateToolCall(start.toolCallID, in: &message) { view in
              guard !view.children.contains(where: { $0.sessionID == start.sessionID }) else {
                return
              }
              view.children.append(
                TranscriptMessage.ChildSessionView(
                  sessionID: start.sessionID, prompt: start.prompt, tools: start.tools))
            }
          }
        }

      case .childSessionEnd(let end):
        if let toolCallID = toolCallByChild[end.sessionID],
          let messageID = messageByToolCall[toolCallID]
        {
          withMessage(messageID) { message in
            mutateToolCall(toolCallID, in: &message) { view in
              guard let index = view.children.firstIndex(where: { $0.sessionID == end.sessionID })
              else { return }
              view.children[index].status = end.status
              view.children[index].answer = end.answer
              view.children[index].waiting = false
            }
          }
        }

      case .childSessionWaiting(let waiting):
        if let toolCallID = toolCallByChild[waiting.sessionID],
          let messageID = messageByToolCall[toolCallID]
        {
          withMessage(messageID) { message in
            mutateToolCall(toolCallID, in: &message) { view in
              guard
                let index = view.children.firstIndex(where: { $0.sessionID == waiting.sessionID })
              else { return }
              view.children[index].waiting = waiting.waiting
            }
          }
        }

      case .permissionRequest(let request):
        state.pendingPermission = request

      case .error(let error):
        if let messageID = error.messageID {
          withMessage(messageID) { $0.error = error }
        } else {
          state.turnError = error
        }

      case .permissionResolved(let resolved):
        if state.pendingPermission?.requestID == resolved.requestID {
          state.pendingPermission = nil
        }
        state.lastPermissionResolution = resolved

      case .turnAccepted(let accepted):
        if turnState == .idle {
          turnState = .accepted(model: accepted.model)
        }

      case .contextSnapshot(let snapshot):
        withMessage(snapshot.messageID) { $0.mentions.append(snapshot) }

      case .verdict, .cardEdit, .hunkReverted:
        break
      case .done:
        turnState = .idle
        state.pendingPermission = nil

      case .agentBoundary(let boundary):
        pendingBoundaries.append((boundary, state.messages.count))

      case .promptQueued(let queued):
        state.queuedPrompts.append(
          QueuedPrompt(
            id: queued.queueID,
            text: queued.text,
            reason: queued.reason,
            notBefore: queued.notBefore
          )
        )

      case .promptDequeued(let dequeued):
        guard let index = state.queuedPrompts.firstIndex(where: { $0.id == dequeued.queueID })
        else { break }
        switch (dequeued.outcome, state.queuedPrompts[index].isFollowUp) {
        case (.delivered, true): state.queuedPrompts[index].state = .delivered
        case (.failed, true): state.queuedPrompts[index].state = .failed
        default: state.queuedPrompts.remove(at: index)
        }

      case .unrecognized:
        break
      }
    }

    let removedIndices: [Int]
    if superseded.isEmpty {
      removedIndices = []
    } else {
      removedIndices = state.messages.indices.filter { superseded.contains(state.messages[$0].id) }
      state.messages.removeAll { superseded.contains($0.id) }
    }
    state.boundaries = pendingBoundaries.map { boundary, rawCount in
      let removedBefore = removedIndices.filter { $0 < rawCount }.count
      return TranscriptBoundary(
        armed: boundary.armed,
        harness: boundary.harness,
        host: boundary.host,
        workspace: boundary.workspace,
        sessionId: boundary.sessionId,
        seededFromTranscript: boundary.seededFromTranscript,
        afterMessageCount: rawCount - removedBefore
      )
    }
    if let pending = state.pendingPermission, let toolCallID = pending.toolCallID,
      let messageID = messageByToolCall[toolCallID], let index = indexByMessage[messageID]
    {
      let message = state.messages[index]
      let turnStopped = message.stopReason == .cancelled || message.stopReason == .error
      let callTerminal = message.segments.contains { segment in
        if case .toolCall(let view) = segment, view.id == toolCallID {
          return view.status == .cancelled || view.status == .failed
        }
        return false
      }
      if turnStopped || callTerminal {
        state.pendingPermission = nil
      }
    }
    if state.pendingPermission != nil, turnState.isRunning {
      turnState = .parked
    }
    state.phase = finishedPhase(of: state, turnState: turnState)

    return state
  }

  static func finishedPhase(of state: TranscriptState, turnState: TurnState) -> SessionPhase {
    if state.pendingPermission != nil { return .awaitingApproval }
    if state.turnError != nil, !turnState.isRunning { return .failed }
    switch turnState {
    case .idle: return .idle
    case .accepted(let model): return .accepted(model: model)
    case .streaming, .parked: return .streaming
    }
  }

  public static let liveOutputTailBytes = 32 * 1024

  static func keepTail(_ output: String) -> String {
    let bytes = Array(output.utf8)
    guard bytes.count > liveOutputTailBytes else { return output }
    var cut = bytes.count - liveOutputTailBytes
    while cut < bytes.count, bytes[cut] & 0xC0 == 0x80 {
      cut += 1
    }
    if let newline = bytes[cut...].firstIndex(of: UInt8(ascii: "\n")) {
      cut = newline + 1
    }
    return String(decoding: bytes[cut...], as: UTF8.self)
  }

  private static func mutateToolCall(
    _ id: ToolCallID,
    in message: inout TranscriptMessage,
    _ mutate: (inout TranscriptMessage.ToolCallView) -> Void
  ) {
    for index in message.segments.indices {
      if case .toolCall(var view) = message.segments[index], view.id == id {
        mutate(&view)
        message.segments[index] = .toolCall(view)
        return
      }
    }
  }
}
