import Foundation
import Testing

@testable import WhelkKit

private struct FirehoseSession: ChatSession {
  var messageID: MessageID
  var tokens: [String]
  var reasoningTokens: [String] = []

  func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent> {
    AsyncStream { continuation in
      continuation.yield(
        .messageStart(MessageStart(messageID: messageID, role: .assistant, model: "mock")))
      for token in reasoningTokens {
        continuation.yield(
          .messageDelta(MessageDelta(messageID: messageID, channel: .reasoning, text: token)))
      }
      for token in tokens {
        continuation.yield(.messageDelta(MessageDelta(messageID: messageID, text: token)))
      }
      continuation.yield(.messageEnd(MessageEnd(messageID: messageID, stopReason: .natural)))
      continuation.yield(.done(Done()))
      continuation.finish()
    }
  }
}

@Suite("Delta batching")
struct DeltaBatchingTests {

  @Test("rapid deltas coalesce into fewer rows with identical projected text")
  func coalescing() async throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation()
    let runner = SessionRunner(store: store)
    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "go")])
    let tokens = (1...200).map { "tok\($0) " }

    try await runner.run(
      request,
      in: conversation.id,
      using: FirehoseSession(messageID: request.assistantMessageID, tokens: tokens),
      options: .init(userText: "go")
    )

    let events = try store.events(for: conversation.id).map(\.event)
    let assistantDeltaRows = events.filter {
      if case .messageDelta(let delta) = $0, delta.messageID == request.assistantMessageID {
        return true
      }
      return false
    }
    #expect(assistantDeltaRows.count < 20)

    let transcript = try store.transcript(for: conversation.id)
    #expect(transcript.messages.last?.text == tokens.joined())
    #expect(!transcript.isStreaming)
  }

  @Test("channel switches flush — reasoning and text never merge")
  func channelBoundary() async throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation()
    let runner = SessionRunner(store: store)
    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "go")])

    try await runner.run(
      request,
      in: conversation.id,
      using: FirehoseSession(
        messageID: request.assistantMessageID,
        tokens: ["visible ", "answer"],
        reasoningTokens: ["thinking ", "hard"]
      ),
      options: .init(userText: "go")
    )

    let transcript = try store.transcript(for: conversation.id)
    let message = try #require(transcript.messages.last)
    #expect(message.reasoningText == "thinking hard")
    #expect(message.text == "visible answer")
    #expect(message.segments.count == 2)
  }

  @Test("a delta stalled mid-stream still flushes via the timer")
  func timerFlush() async throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation()
    let runner = SessionRunner(store: store, flushInterval: .milliseconds(20))
    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "go")])

    let session = ScriptedHangSession(messageID: request.assistantMessageID)
    let runTask = Task {
      try await runner.run(request, in: conversation.id, using: session)
    }

    var flushed = false
    for _ in 0..<PollBudget.turns {
      if try store.transcript(for: conversation.id).messages.last?.text == "stranded" {
        flushed = true
        break
      }
      try await Task.sleep(for: .milliseconds(10))
    }
    #expect(flushed)

    await runner.stop()
    try await runTask.value
  }
}

private struct ScriptedHangSession: ChatSession {
  var messageID: MessageID

  func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent> {
    AsyncStream { continuation in
      let task = Task {
        continuation.yield(.messageStart(MessageStart(messageID: messageID, role: .assistant)))
        continuation.yield(.messageDelta(MessageDelta(messageID: messageID, text: "stranded")))
        try? await Task.sleep(for: .seconds(60))
        continuation.finish()
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }
}
