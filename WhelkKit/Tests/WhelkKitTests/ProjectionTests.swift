import Foundation
import Testing

@testable import WhelkKit

@Suite("Conversation projection")
struct ProjectionTests {
  private let m1 = MessageID("m1")
  private let m2 = MessageID("m2")

  @Test("text deltas coalesce into one segment")
  func textCoalescing() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: m1, role: .assistant)),
      .messageDelta(MessageDelta(messageID: m1, text: "a")),
      .messageDelta(MessageDelta(messageID: m1, text: "b")),
      .messageDelta(MessageDelta(messageID: m1, text: "c")),
    ])
    #expect(state.messages.first?.segments == [.text("abc")])
  }

  @Test("reasoning then text produces ordered, separate segments")
  func channelSegments() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: m1, role: .assistant)),
      .messageDelta(MessageDelta(messageID: m1, channel: .reasoning, text: "hmm ")),
      .messageDelta(MessageDelta(messageID: m1, channel: .reasoning, text: "ok")),
      .messageDelta(MessageDelta(messageID: m1, text: "Hi")),
    ])
    #expect(state.messages.first?.segments == [.reasoning("hmm ok"), .text("Hi")])
    #expect(state.messages.first?.reasoningText == "hmm ok")
    #expect(state.messages.first?.text == "Hi")
  }

  @Test("tool call lifecycle: args accumulate, status lands")
  func toolCallLifecycle() {
    let tool = ToolCallID("t1")
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: m1, role: .assistant)),
      .toolCallStart(ToolCallStart(toolCallID: tool, messageID: m1, name: "get_tide")),
      .toolCallUpdate(ToolCallUpdate(toolCallID: tool, argumentsFragment: "{\"a\":")),
      .toolCallUpdate(ToolCallUpdate(toolCallID: tool, argumentsFragment: "1}")),
      .toolCallEnd(ToolCallEnd(toolCallID: tool, status: .completed)),
    ])
    guard case .toolCall(let view)? = state.messages.first?.segments.first else {
      Issue.record("expected toolCall segment")
      return
    }
    #expect(view.name == "get_tide")
    #expect(view.arguments == "{\"a\":1}")
    #expect(view.status == .completed)
    #expect(view.source == nil, "a local tool call has no connector source")
  }

  @Test("child sessions nest under the call that started them, and each end lands on its child")
  func childSessionsNest() {
    let tool = ToolCallID("t1")
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: m1, role: .assistant)),
      .toolCallStart(ToolCallStart(toolCallID: tool, messageID: m1, name: "delegate")),
      .childSessionStart(ChildSessionStart(toolCallID: tool, sessionID: "a", prompt: "audit a")),
      .childSessionStart(ChildSessionStart(toolCallID: tool, sessionID: "b", prompt: "audit b")),
      .childSessionWaiting(ChildSessionWaiting(sessionID: "a", waiting: true)),
      .childSessionEnd(ChildSessionEnd(sessionID: "b", status: .completed, answer: "b is clean")),
      .childSessionEnd(ChildSessionEnd(sessionID: "x", status: .failed)),
    ])
    guard case .toolCall(let view)? = state.messages.first?.segments.first else {
      Issue.record("expected toolCall segment")
      return
    }
    #expect(view.children.count == 2, "an end for a child this log never started adds nothing")
    #expect(view.children.map(\.sessionID) == ["a", "b"])
    #expect(view.children[0].status == nil)
    #expect(view.children[0].waiting, "a waiting event marks the child")
    #expect(view.children[1].status == .completed)
    #expect(view.children[1].answer == "b is clean")
  }

  @Test("a child end clears the waiting flag")
  func childEndClearsWaiting() {
    let tool = ToolCallID("t1")
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: m1, role: .assistant)),
      .toolCallStart(ToolCallStart(toolCallID: tool, messageID: m1, name: "delegate")),
      .childSessionStart(ChildSessionStart(toolCallID: tool, sessionID: "a", prompt: "audit a")),
      .childSessionWaiting(ChildSessionWaiting(sessionID: "a", waiting: true)),
      .childSessionEnd(ChildSessionEnd(sessionID: "a", status: .completed, answer: "done")),
    ])
    guard case .toolCall(let view)? = state.messages.first?.segments.first else {
      Issue.record("expected toolCall segment")
      return
    }
    #expect(view.children.count == 1)
    #expect(view.children[0].status == .completed)
    #expect(!view.children[0].waiting, "an end clears waiting")
  }

  @Test("connector tool call carries its source into the view")
  func connectorToolCallSource() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: m1, role: .assistant)),
      .toolCallStart(
        ToolCallStart(
          toolCallID: ToolCallID("t1"),
          messageID: m1,
          name: "github.list_prs",
          source: ToolSource(connectorID: "github", badged: true)
        )),
    ])
    guard case .toolCall(let view)? = state.messages.first?.segments.first else {
      Issue.record("expected toolCall segment")
      return
    }
    #expect(view.source == ToolSource(connectorID: "github", badged: true))
  }

  @Test("streaming flags: on at assistant start, off at done; per-message until end")
  func streamingFlags() {
    var events: [SessionEvent] = [
      .messageStart(MessageStart(messageID: m1, role: .assistant)),
      .messageDelta(MessageDelta(messageID: m1, text: "…")),
    ]
    let mid = ConversationProjection.reduce(events)
    #expect(mid.isStreaming)
    #expect(mid.messages.first?.isStreaming == true)

    events += [
      .messageEnd(MessageEnd(messageID: m1, stopReason: .natural)),
      .done(Done()),
    ]
    let after = ConversationProjection.reduce(events)
    #expect(!after.isStreaming)
    #expect(after.messages.first?.isStreaming == false)
  }

  @Test("errors attach to their message; pre-start errors are turn errors")
  func errorAttachment() {
    let attached = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: m1, role: .assistant)),
      .messageDelta(MessageDelta(messageID: m1, text: "partial")),
      .error(SessionError(code: .network, message: "dropped", messageID: m1)),
      .messageEnd(MessageEnd(messageID: m1, stopReason: .error)),
      .done(Done()),
    ])
    #expect(attached.messages.first?.error?.code == .network)
    #expect(attached.messages.first?.text == "partial")
    #expect(attached.turnError == nil)

    let preStart = ConversationProjection.reduce([
      .error(SessionError(code: .network, message: "unreachable")),
      .done(Done()),
    ])
    #expect(preStart.turnError?.message == "unreachable")
    #expect(preStart.messages.isEmpty)
  }

  @Test("supersedes hides the replaced message from the transcript")
  func supersedes() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: m1, role: .assistant)),
      .messageDelta(MessageDelta(messageID: m1, text: "first try")),
      .messageEnd(MessageEnd(messageID: m1, stopReason: .natural)),
      .done(Done()),
      .messageStart(MessageStart(messageID: m2, role: .assistant, supersedes: m1)),
      .messageDelta(MessageDelta(messageID: m2, text: "second try")),
      .messageEnd(MessageEnd(messageID: m2, stopReason: .natural)),
      .done(Done()),
    ])
    #expect(state.messages.map(\.id) == [m2])
    #expect(state.messages.first?.text == "second try")
  }

  @Test("a new turn clears the previous turn error")
  func turnErrorClears() {
    let state = ConversationProjection.reduce([
      .error(SessionError(code: .network, message: "unreachable")),
      .done(Done()),
      .messageStart(MessageStart(messageID: m2, role: .assistant)),
    ])
    #expect(state.turnError == nil)
    #expect(state.isStreaming)
  }

  @Test("unrecognized events are inert")
  func inertEvents() {
    let state = ConversationProjection.reduce([
      .unrecognized(UnrecognizedEvent(type: "from_the_future"))
    ])
    #expect(state == TranscriptState())
  }
}

@Suite("Permission projection")
struct PermissionProjectionTests {

  private func permissionEvent(id: String = "per_1", toolCallID: String? = "c1") -> SessionEvent {
    .permissionRequest(
      PermissionRequest(
        requestID: PermissionRequestID(id),
        toolCallID: toolCallID.map { ToolCallID($0) },
        title: "Allow bash?",
        detail: "uname -a",
        options: [
          PermissionOption(id: PermissionOptionID("once"), label: "Allow once", kind: .allow),
          PermissionOption(
            id: PermissionOptionID("always"), label: "Always allow", kind: .allowAlways),
          PermissionOption(id: PermissionOptionID("reject"), label: "Don't allow", kind: .deny),
        ]
      ))
  }

  @Test("a permission request surfaces as pending state")
  func pendingPermission() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant)),
      permissionEvent(),
    ])
    #expect(state.pendingPermission?.requestID == PermissionRequestID("per_1"))
    #expect(state.pendingPermission?.options.count == 3)
  }

  @Test("the pending permission clears when its tool call ends")
  func clearsOnToolEnd() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant)),
      .toolCallStart(
        ToolCallStart(toolCallID: ToolCallID("c1"), messageID: MessageID("m1"), name: "bash")),
      permissionEvent(toolCallID: "c1"),
      .toolCallEnd(ToolCallEnd(toolCallID: ToolCallID("c1"), status: .completed)),
    ])
    #expect(state.pendingPermission == nil)
  }

  @Test("the pending permission clears when its tool call starts to stream output")
  func clearsOnToolOutput() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant)),
      .toolCallStart(
        ToolCallStart(toolCallID: ToolCallID("c1"), messageID: MessageID("m1"), name: "bash")),
      permissionEvent(toolCallID: "c1"),
      .toolCallOutput(ToolCallOutput(toolCallID: ToolCallID("c1"), text: "running 48 tests\n")),
    ])
    #expect(state.pendingPermission == nil)
    guard case .toolCall(let call)? = state.messages.first?.segments.first else {
      Issue.record("The tool call should be the first segment")
      return
    }
    #expect(call.liveOutput == "running 48 tests\n")
  }

  @Test("a non-tool-bound permission clears when the turn resumes streaming")
  func clearsOnResumedActivity() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant)),
      permissionEvent(toolCallID: nil),
      .messageDelta(MessageDelta(messageID: MessageID("m1"), text: "resumed")),
    ])
    #expect(state.pendingPermission == nil)
  }

  @Test("a steer typed while the ask is parked does NOT dismiss the banner")
  func userActivityKeepsPermission() {
    let user = MessageID.generate()
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant)),
      permissionEvent(),
      .messageStart(MessageStart(messageID: user, role: .user)),
      .messageDelta(MessageDelta(messageID: user, text: "also check the tides")),
      .messageEnd(MessageEnd(messageID: user, stopReason: .natural)),
    ])
    #expect(state.pendingPermission != nil)
  }

  @Test("an arm boundary folds to an ordered divider after the messages so far")
  func armBoundaryDivider() throws {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: MessageID("m1"), role: .user)),
      .messageEnd(MessageEnd(messageID: MessageID("m1"), stopReason: .natural)),
      .agentBoundary(
        AgentBoundary(
          armed: true, harness: "opencode", host: "http://gpu-box:41234",
          workspace: "~/whelk", sessionId: "sess_1", seededFromTranscript: true)),
      .messageStart(MessageStart(messageID: MessageID("m2"), role: .assistant)),
      .messageEnd(MessageEnd(messageID: MessageID("m2"), stopReason: .natural)),
    ])
    #expect(state.boundaries.count == 1)
    let boundary = try #require(state.boundaries.first)
    #expect(boundary.armed)
    #expect(boundary.harness == "opencode")
    #expect(boundary.workspace == "~/whelk")
    #expect(boundary.sessionId == "sess_1")
    #expect(boundary.seededFromTranscript)
    #expect(boundary.afterMessageCount == 1)
  }

  @Test("a boundary's position shifts when an earlier message is superseded")
  func boundaryPositionSurvivesSupersession() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: MessageID("m1"), role: .user)),
      .messageStart(
        MessageStart(messageID: MessageID("m2"), role: .user, supersedes: MessageID("m1"))),
      .agentBoundary(AgentBoundary(armed: true)),
    ])
    #expect(state.messages.map(\.id) == [MessageID("m2")])
    #expect(state.boundaries.first?.afterMessageCount == 1)
  }

  @Test("the pending permission clears when the turn ends")
  func clearsOnDone() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant)),
      permissionEvent(),
      .done(Done()),
    ])
    #expect(state.pendingPermission == nil)
  }
}

@Suite("Rust projector wire shape")
struct RustProjectorWireTests {
  @Test("the camelCase spelling does not satisfy the time")
  func camelCaseIsNotTheKey() throws {
    let json = #"""
      {"messages":[{"id":"m1","role":"assistant","segments":[],"startedAtMs":1700000000000}],"boundaries":[]}
      """#
    let state = try JSONDecoder().decode(TranscriptState.self, from: Data(json.utf8))
    #expect(state.messages.first?.startedAtMs == nil)
  }

  @Test("Swift decodes the Rust TranscriptState JSON exactly")
  func decodesRustOutput() throws {
    let json = #"""
      {"messages":[{"id":"m1","role":"assistant","model":"qwen","server":null,"supersedes":null,"segments":[{"Reasoning":"thinking"},{"Text":"Hello"},{"ToolCall":{"id":"t1","name":"get","arguments":"{}","status":"completed","result":null}}],"stop_reason":"tool_use","usage":{"prompt_tokens":12,"completion_tokens":8,"total_tokens":20},"error":null,"started_at_ms":1700000000000}],"boundaries":[],"turn_error":null,"pending_permission":null}
      """#
    let state = try JSONDecoder().decode(TranscriptState.self, from: Data(json.utf8))

    #expect(state.messages.count == 1)
    #expect(!state.isStreaming)
    #expect(state.turnError == nil)
    #expect(state.pendingPermission == nil)

    let message = try #require(state.messages.first)
    #expect(message.id == MessageID("m1"))
    #expect(message.role == .assistant)
    #expect(message.model == "qwen")
    #expect(message.text == "Hello")
    #expect(message.reasoningText == "thinking")
    #expect(message.stopReason == .toolUse)
    #expect(message.usage == TokenUsage(promptTokens: 12, completionTokens: 8, totalTokens: 20))
    #expect(message.startedAtMs == 1_700_000_000_000)
    #expect(message.startedAt == Date(timeIntervalSince1970: 1_700_000_000))

    guard case .toolCall(let tool)? = message.segments.last else {
      Issue.record("expected a toolCall segment last, got \(message.segments)")
      return
    }
    #expect(tool.id == ToolCallID("t1"))
    #expect(tool.name == "get")
    #expect(tool.status == .completed)
  }

  @Test("decodes a Rust TranscriptState carrying a full pending_permission")
  func decodesPendingPermission() throws {
    let json = #"""
      {"messages":[{"id":"m1","role":"assistant","model":null,"server":null,"supersedes":null,"segments":[],"stop_reason":null,"usage":null,"error":null}],"boundaries":[],"turn_error":null,"pending_permission":{"request_id":"p1","tool_call_id":"c9","title":"Run?","detail":"host probe","options":[{"id":"once","label":"Allow once","kind":"allow"},{"id":"always","label":"Always","kind":"allow_always"}],"kind":"bash","patterns":["uname -a"],"always_scope":["uname *"],"working_directory":"~/p","agent":"build"}}
      """#
    let state = try JSONDecoder().decode(TranscriptState.self, from: Data(json.utf8))
    let perm = try #require(state.pendingPermission)
    #expect(perm.requestID == PermissionRequestID("p1"))
    #expect(perm.toolCallID == ToolCallID("c9"))
    #expect(perm.kind == "bash")
    #expect(perm.patterns == ["uname -a"])
    #expect(perm.alwaysScope == ["uname *"])
    #expect(perm.workingDirectory == "~/p")
    #expect(perm.agent == "build")
    #expect(perm.options.map(\.kind) == [.allow, .allowAlways])
  }

  @Test("decodes a Rust TranscriptState carrying a turn_error")
  func decodesTurnError() throws {
    let json = #"""
      {"messages":[],"boundaries":[],"turn_error":{"code":"network","message":"unreachable","underlying":"x"},"pending_permission":null}
      """#
    let state = try JSONDecoder().decode(TranscriptState.self, from: Data(json.utf8))
    let error = try #require(state.turnError)
    #expect(error.code == .network)
    #expect(error.message == "unreachable")
    #expect(error.underlying == "x")
    #expect(state.messages.isEmpty)
    #expect(!state.isStreaming)
  }
}

@Suite("A withdrawn permission")
struct WithdrawnPermissionTests {

  private func ask(_ id: String) -> PermissionRequest {
    PermissionRequest(
      requestID: PermissionRequestID(id),
      title: "Run?",
      options: [PermissionOption(id: PermissionOptionID("allow"), label: "Allow", kind: .allow)]
    )
  }

  @Test("stops being pending, so the card comes down")
  func clearsPending() throws {
    let state = ConversationProjection.reduce([
      .permissionRequest(ask("p1")),
      .permissionResolved(
        PermissionResolved(requestID: PermissionRequestID("p1"), resolution: .withdrawn)),
    ])
    #expect(state.pendingPermission == nil)
  }

  @Test("a stale resolution leaves a newer ask alone")
  func matchesByID() throws {
    let state = ConversationProjection.reduce([
      .permissionRequest(ask("old")),
      .permissionRequest(ask("new")),
      .permissionResolved(
        PermissionResolved(requestID: PermissionRequestID("old"), resolution: .withdrawn)),
    ])
    #expect(state.pendingPermission?.requestID == PermissionRequestID("new"))
  }
}

@Suite("Queued prompts")
struct QueuedPromptProjectionTests {

  @Test("a queued prompt is visible but is not a message")
  func queuedIsNotAMessage() {
    let state = ConversationProjection.reduce([
      .promptQueued(
        PromptQueued(
          queueID: QueueID("q1"), text: "open a PR", reason: .rateLimit, notBefore: 1_785_000_000
        ))
    ])
    #expect(state.queuedPrompts.map(\.text) == ["open a PR"])
    #expect(state.messages.isEmpty)
    #expect(state.queuedPrompts.first?.readyAt == Date(timeIntervalSince1970: 1_785_000_000))
  }

  @Test(
    "every dequeue outcome clears the prompt",
    arguments: [
      QueueOutcome.sent, .cancelled, .failed,
    ])
  func dequeueClears(outcome: QueueOutcome) {
    let state = ConversationProjection.reduce([
      .promptQueued(PromptQueued(queueID: QueueID("q1"), text: "x", reason: .rateLimit)),
      .promptDequeued(PromptDequeued(queueID: QueueID("q1"), outcome: outcome)),
    ])
    #expect(state.queuedPrompts.isEmpty)
  }

  @Test("prompts keep their order, and a dequeue only removes its own")
  func orderAndIdentity() {
    let state = ConversationProjection.reduce([
      .promptQueued(PromptQueued(queueID: QueueID("q1"), text: "first", reason: .rateLimit)),
      .promptQueued(PromptQueued(queueID: QueueID("q2"), text: "second", reason: .contextLimit)),
      .promptDequeued(PromptDequeued(queueID: QueueID("q1"), outcome: .sent)),
    ])
    #expect(state.queuedPrompts.map(\.text) == ["second"])
    #expect(state.queuedPrompts.first?.reason == .contextLimit)
  }

  @Test("a server that named no reset time says so rather than inventing one")
  func noResetTime() {
    let state = ConversationProjection.reduce([
      .promptQueued(PromptQueued(queueID: QueueID("q1"), text: "x", reason: .rateLimit))
    ])
    #expect(state.queuedPrompts.first?.readyAt == nil)
  }
}

@Suite("A queued prompt is a resting state, not an interrupted turn")
struct QueuedPromptRestingTailTests {

  @Test("a log ending in prompt_queued is not repaired at launch")
  func queuedTailIsNotDamage() throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation(title: "queued")
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("u1"), role: .user)),
        .messageEnd(MessageEnd(messageID: MessageID("u1"), stopReason: .natural)),
        .error(SessionError(code: .rateLimited, message: "refused", retryAfter: 1)),
        .done(Done()),
        .promptQueued(PromptQueued(queueID: QueueID("q1"), text: "later", reason: .rateLimit)),
      ], to: conversation.id)

    try store.repairInterruptedConversations()

    let events = try store.events(for: conversation.id).map(\.event)
    #expect(
      events.last
        == .promptQueued(
          PromptQueued(queueID: QueueID("q1"), text: "later", reason: .rateLimit)
        ))
    #expect(try store.transcript(for: conversation.id).queuedPrompts.count == 1)
  }
}

@Suite("Turn state projection")
struct TurnStateProjectionTests {
  private func accepted(_ model: String?) -> SessionEvent {
    .turnAccepted(TurnAccepted(model: model))
  }

  private func assistantStart(_ id: String) -> SessionEvent {
    .messageStart(MessageStart(messageID: MessageID(id), role: .assistant))
  }

  private func ask(_ id: String) -> SessionEvent {
    .permissionRequest(
      PermissionRequest(requestID: PermissionRequestID(id), title: "Run it?", options: [])
    )
  }

  @Test("accept through done")
  func acceptThroughDone() {
    #expect(ConversationProjection.reduce([]).phase == .idle)
    #expect(!ConversationProjection.reduce([]).phase.isRunning)

    let a = ConversationProjection.reduce([accepted("qwen3-30b")])
    #expect(a.phase == .accepted(model: "qwen3-30b"))
    #expect(a.phase.isRunning)
    #expect(!a.isStreaming)

    let streaming = ConversationProjection.reduce([accepted("qwen3-30b"), assistantStart("m1")])
    #expect(streaming.phase == .streaming)
    #expect(streaming.isStreaming)

    let ended = ConversationProjection.reduce([
      accepted("qwen3-30b"), assistantStart("m1"), .done(Done()),
    ])
    #expect(ended.phase == .idle)
    #expect(!ended.phase.isRunning)
  }

  @Test("an acceptance during a stream is ignored")
  func reacceptIsIgnored() {
    let state = ConversationProjection.reduce([
      accepted("a"), assistantStart("m1"), accepted("b"),
    ])
    #expect(state.phase == .streaming)
  }

  @Test("an acceptance without a model is still accepted")
  func acceptedWithoutModel() {
    #expect(ConversationProjection.reduce([accepted(nil)]).phase == .accepted(model: nil))
  }

  @Test("a pending question parks the turn")
  func pendingQuestionParks() {
    let parked = ConversationProjection.reduce([
      accepted("m"), assistantStart("m1"), ask("p1"),
    ])
    #expect(parked.phase == .awaitingApproval)
    #expect(parked.phase.isRunning, "a parked turn has not ended")

    let ended = ConversationProjection.reduce([
      accepted("m"), assistantStart("m1"), ask("p1"), .done(Done()),
    ])
    #expect(ended.phase == .idle)
  }

}

@Suite("Token counts a server can lie about")
struct TokenCountTests {
  private let m1 = MessageID("m1")
  private let m2 = MessageID("m2")

  @Test("adding a token count saturates rather than trapping")
  func tokenAdditionSaturates() {
    #expect(addingTokens(3, 4) == 7)
    #expect(addingTokens(Int.max, 1) == Int.max)
    #expect(addingTokens(Int.max, Int.max) == Int.max)
  }

  @Test("a negative token count is clamped, never subtracted")
  func negativeTokenCountsAreClamped() {
    #expect(addingTokens(10, -3) == 10)
    #expect(addingTokens(0, -9000) == 0)
  }

  @Test("a folded transcript survives absurd counts from a server")
  func totalUsageSurvivesAbsurdCounts() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: m1, role: .assistant)),
      .messageEnd(
        MessageEnd(
          messageID: m1,
          stopReason: .natural,
          usage: TokenUsage(promptTokens: Int.max, completionTokens: Int.max)
        )),
      .done(Done()),
      .messageStart(MessageStart(messageID: m2, role: .assistant)),
      .messageEnd(
        MessageEnd(
          messageID: m2,
          stopReason: .natural,
          usage: TokenUsage(promptTokens: Int.max, completionTokens: -50)
        )),
      .done(Done()),
    ])
    let usage = state.totalUsage
    #expect(usage.promptTokens == Int.max)
    #expect(usage.completionTokens == Int.max)
    #expect(usage.totalTokens == Int.max)
  }
}

@Suite("Mention projection")
struct MentionProjectionTests {
  private func snapshot(_ message: String, _ mention: String, text: String? = nil)
    -> SessionEvent
  {
    .contextSnapshot(
      ContextSnapshot(
        messageID: MessageID(message),
        mention: mention,
        text: text ?? "the text of \(mention)",
        files: [SnapshotFile(path: "\(mention)/a.rs", bytes: 10)]
      ))
  }

  private func user(_ id: String) -> SessionEvent {
    .messageStart(MessageStart(messageID: MessageID(id), role: .user))
  }

  @Test("a mention lands on the turn it was injected into")
  func landsOnItsTurn() {
    let state = ConversationProjection.reduce([user("m1"), snapshot("m1", "docs")])

    #expect(state.messages.count == 1, "a mention is not a turn of its own")
    #expect(state.messages[0].mentions.count == 1)
    #expect(state.messages[0].mentions.first?.mention == "docs")
  }

  @Test("several mentions on one turn keep the order they were injected in")
  func keepsOrder() {
    let state = ConversationProjection.reduce([
      user("m1"), snapshot("m1", "docs"), snapshot("m1", "src"),
    ])

    #expect(state.messages[0].mentions.map(\.mention) == ["docs", "src"])
  }

  @Test("a re-mention is a second snapshot and never a replacement")
  func reMentionAppends() {
    let state = ConversationProjection.reduce([
      user("m1"),
      snapshot("m1", "docs"),
      snapshot("m1", "docs", text: "the text after the edit"),
    ])

    #expect(state.messages[0].mentions.count == 2)
    #expect(state.messages[0].mentions[0].text == "the text of docs")
    #expect(state.messages[0].mentions[1].text == "the text after the edit")
  }

  @Test("a mention whose turn is not in this log is dropped rather than rendered loose")
  func orphanIsDropped() {
    let state = ConversationProjection.reduce([user("m1"), snapshot("m2", "docs")])

    #expect(state.messages.count == 1)
    #expect(state.messages[0].mentions.isEmpty)
  }

  @Test("a turn with no mention carries none")
  func noMentionIsEmpty() {
    #expect(ConversationProjection.reduce([user("m1")]).messages[0].mentions.isEmpty)
  }

  @Test("a limit this build does not know reads as unknown rather than failing")
  func unknownLimitDecodes() throws {
    let json = """
      {"type":"context_snapshot","message_id":"m1","mention":"docs/","text":"x",\
      "files":[],"limit":"quota"}
      """
    let event = try JSONDecoder().decode(SessionEvent.self, from: Data(json.utf8))

    guard case .contextSnapshot(let snapshot) = event else {
      Issue.record("expected a context snapshot")
      return
    }
    #expect(snapshot.limit == .unknown)
    #expect(snapshot.text == "x")
  }
}
