import Foundation
import Testing

@testable import WhelkKit

private struct ScriptedChatSession: ChatSession {
  var events: [SessionEvent]
  var interEventDelay: Duration?
  var hangAfterScript = false
  var beforeEvent: (@Sendable (Int) -> Void)?

  func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent> {
    AsyncStream { continuation in
      let task = Task {
        for (index, event) in events.enumerated() {
          if let delay = interEventDelay {
            try? await Task.sleep(for: delay)
          }
          if Task.isCancelled { break }
          beforeEvent?(index)
          continuation.yield(event)
        }
        if hangAfterScript {
          try? await Task.sleep(for: .seconds(60))
        }
        continuation.finish()
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }
}

@Suite("Session runner")
struct SessionRunnerTests {

  private func makeStore() throws -> ConversationStore {
    ConversationStore(record: try WhelkRecord.inMemory())
  }

  private func assistantScript(for id: MessageID) -> [SessionEvent] {
    [
      .messageStart(MessageStart(messageID: id, role: .assistant, model: "mock")),
      .messageDelta(MessageDelta(messageID: id, text: "Hello")),
      .messageEnd(MessageEnd(messageID: id, stopReason: .natural)),
      .done(Done()),
    ]
  }

  @Test("a nil userText appends no user turn, so a pre-logged one isn't duplicated")
  func nilUserTextAppendsNothing() async throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let runner = SessionRunner(store: store)
    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "hi")])

    let userID = MessageID.generate()
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: userID, role: .user)),
        .messageDelta(MessageDelta(messageID: userID, text: "hi")),
        .messageEnd(MessageEnd(messageID: userID, stopReason: .natural)),
      ], to: conversation.id)

    try await runner.run(
      request,
      in: conversation.id,
      using: ScriptedChatSession(events: assistantScript(for: request.assistantMessageID)),
      options: .init(userText: nil)
    )

    let transcript = try store.transcript(for: conversation.id)
    #expect(transcript.messages.map(\.role) == [.user, .assistant])
    #expect(transcript.messages.first?.text == "hi")
  }

  @Test("a completed turn lands user + assistant events, terminated exactly once")
  func happyPath() async throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let runner = SessionRunner(store: store)
    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "hi")])

    try await runner.run(
      request,
      in: conversation.id,
      using: ScriptedChatSession(events: assistantScript(for: request.assistantMessageID)),
      options: .init(userText: "hi")
    )

    let events = try store.events(for: conversation.id).map(\.event)
    let doneCount = events.filter {
      if case .done = $0 { return true }
      return false
    }.count
    #expect(doneCount == 1)
    #expect(events.count == 7)

    let transcript = try store.transcript(for: conversation.id)
    #expect(transcript.messages.map(\.role) == [.user, .assistant])
    #expect(transcript.messages.first?.text == "hi")
    #expect(transcript.messages.last?.text == "Hello")
    #expect(!transcript.isStreaming)
  }

  @Test("a stream that dies without terminal events gets them synthesized")
  func synthesizedTermination() async throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let runner = SessionRunner(store: store)
    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "hi")])

    try await runner.run(
      request,
      in: conversation.id,
      using: ScriptedChatSession(events: [
        .messageStart(MessageStart(messageID: request.assistantMessageID, role: .assistant)),
        .messageDelta(MessageDelta(messageID: request.assistantMessageID, text: "partial")),
      ]),
      options: .init(userText: "hi")
    )

    let transcript = try store.transcript(for: conversation.id)
    #expect(!transcript.isStreaming)
    #expect(transcript.messages.last?.text == "partial")
    #expect(transcript.messages.last?.stopReason == .cancelled)
  }

  @Test("stop() mid-stream terminates the log with a cancelled messageEnd")
  func stopMidStream() async throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let runner = SessionRunner(store: store)
    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "hi")])

    let session = ScriptedChatSession(
      events: [
        .messageStart(MessageStart(messageID: request.assistantMessageID, role: .assistant)),
        .messageDelta(MessageDelta(messageID: request.assistantMessageID, text: "stream")),
      ],
      hangAfterScript: true
    )

    let runTask = Task {
      try await runner.run(
        request, in: conversation.id, using: session, options: .init(userText: "hi"))
    }

    for _ in 0..<200 {
      let transcript = try store.transcript(for: conversation.id)
      if transcript.messages.last?.text == "stream" { break }
      try await Task.sleep(for: .milliseconds(10))
    }
    await runner.stop()
    try await runTask.value

    let events = try store.events(for: conversation.id).map(\.event)
    let doneCount = events.filter {
      if case .done = $0 { return true }
      return false
    }.count
    #expect(doneCount == 1)
    let transcript = try store.transcript(for: conversation.id)
    #expect(!transcript.isStreaming)
    #expect(transcript.messages.last?.stopReason == .cancelled)
    #expect(transcript.messages.last?.text == "stream")
  }

  @Test("assistantSupersedes is stamped onto the streamed messageStart")
  func supersedesStamping() async throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let runner = SessionRunner(store: store)
    let oldAssistant = MessageID("old-assistant")

    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: oldAssistant, role: .assistant)),
        .messageDelta(MessageDelta(messageID: oldAssistant, text: "first")),
        .messageEnd(MessageEnd(messageID: oldAssistant, stopReason: .natural)),
        .done(Done()),
      ], to: conversation.id)

    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "hi")])
    try await runner.run(
      request,
      in: conversation.id,
      using: ScriptedChatSession(events: assistantScript(for: request.assistantMessageID)),
      options: .init(assistantSupersedes: oldAssistant)
    )

    let transcript = try store.transcript(for: conversation.id)
    #expect(transcript.messages.map(\.id) == [request.assistantMessageID])
    #expect(transcript.messages.first?.text == "Hello")
    #expect(transcript.messages.first?.supersedes == oldAssistant)
  }

  @Test("a second run while busy throws, without corrupting the active turn")
  func busyThrows() async throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let runner = SessionRunner(store: store)
    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "hi")])

    let slowSession = ScriptedChatSession(
      events: assistantScript(for: request.assistantMessageID),
      interEventDelay: .milliseconds(50)
    )
    let runTask = Task {
      try await runner.run(
        request, in: conversation.id, using: slowSession, options: .init(userText: "hi"))
    }
    try await Task.sleep(for: .milliseconds(20))

    await #expect(throws: SessionRunner.RunnerError.self) {
      try await runner.run(request, in: conversation.id, using: slowSession)
    }
    try await runTask.value

    let events = try store.events(for: conversation.id).map(\.event)
    let doneCount = events.filter {
      if case .done = $0 { return true }
      return false
    }.count
    #expect(doneCount == 1)
  }

  @Test("a refused write stops the turn and says so, rather than truncating it quietly")
  func refusedWriteStopsTheTurn() async throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let runner = SessionRunner(store: store)
    let assistant = MessageID("a1")

    let session = ScriptedChatSession(
      events: assistantScript(for: assistant),
      beforeEvent: { index in
        if index == 2 { try? store.deleteConversation(id: conversation.id) }
      }
    )
    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "hi")])

    do {
      try await runner.run(request, in: conversation.id, using: session)
      Issue.record("the runner must not report a clean turn after a refused write")
    } catch let error as SessionRunner.RunnerError {
      guard case .recordWriteFailed = error else {
        Issue.record("expected recordWriteFailed, got \(error)")
        return
      }
      #expect(error.userMessage.contains("storage"))
    }
  }

  @Test("the write-failure terminal leaves the log terminated, not streaming")
  func writeFailureTerminalIsResting() throws {
    let assistant = MessageID("a3")
    let state = try ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: assistant, role: .assistant)),
      .messageDelta(MessageDelta(messageID: assistant, text: "half a rep")),
      .error(
        SessionError(
          code: .unknown,
          message: SessionRunner.RunnerError.recordWriteFailed(underlying: "").userMessage,
          messageID: assistant
        )),
      .messageEnd(MessageEnd(messageID: assistant, stopReason: .error)),
      .done(Done()),
    ])
    #expect(!state.isStreaming, "the composer must offer Send again")
    #expect(state.phase == .idle)
    #expect(state.messages.first?.text == "half a rep")
    #expect(state.messages.first?.error?.message.contains("storage") == true)
  }

  @Test("a reply that finished keeps its natural end when a later write fails")
  func finishedReplyKeepsItsNaturalEnd() throws {
    let assistant = MessageID("a4")
    let state = try ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: assistant, role: .assistant)),
      .messageDelta(MessageDelta(messageID: assistant, text: "the whole reply")),
      .messageEnd(MessageEnd(messageID: assistant, stopReason: .natural)),
      .error(
        SessionError(
          code: .unknown,
          message: SessionRunner.RunnerError.recordWriteFailed(underlying: "").userMessage,
          messageID: assistant
        )),
      .done(Done()),
    ])
    #expect(!state.isStreaming)
    #expect(state.messages.first?.text == "the whole reply")
    #expect(
      state.messages.first?.stopReason == .natural,
      "a reply that arrived whole must not read as errored"
    )
  }

  @Test("a failure before the first token still leaves a reason in the record")
  func failureBeforeTheFirstTokenIsVisible() throws {
    let state = try ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: MessageID("u1"), role: .user)),
      .messageEnd(MessageEnd(messageID: MessageID("u1"), stopReason: .natural)),
      .error(
        SessionError(
          code: .unknown,
          message: SessionRunner.RunnerError.recordWriteFailed(underlying: "").userMessage,
          messageID: nil
        )),
      .done(Done()),
    ])
    #expect(!state.isStreaming)
    #expect(state.turnError?.message.contains("storage") == true)
  }

  @Test("an error naming a message the fold never saw is not visible")
  func attachedErrorWithNoMessageIsLost() throws {
    let state = try ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: MessageID("u1"), role: .user)),
      .messageEnd(MessageEnd(messageID: MessageID("u1"), stopReason: .natural)),
      .error(SessionError(code: .unknown, message: "refused", messageID: MessageID("never"))),
      .done(Done()),
    ])
    #expect(state.turnError == nil, "this is why the runner leaves the id off")
  }

  @Test("a turn that writes cleanly throws nothing")
  func healthyTurnThrowsNothing() async throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let runner = SessionRunner(store: store)
    let assistant = MessageID("a2")
    let session = ScriptedChatSession(events: assistantScript(for: assistant))
    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "hi")])

    try await runner.run(request, in: conversation.id, using: session)
    let events = try store.events(for: conversation.id).map(\.event)
    #expect(
      events.contains {
        if case .done = $0 { return true }
        return false
      })
    #expect(
      !events.contains {
        if case .error = $0 { return true }
        return false
      })
  }
}
