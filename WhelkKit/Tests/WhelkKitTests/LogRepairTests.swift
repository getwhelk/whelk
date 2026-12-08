import Foundation
import Testing

@testable import WhelkKit

@Suite("Interrupted-log repair")
struct LogRepairTests {

  private func makeStore() throws -> ConversationStore {
    ConversationStore(record: try WhelkRecord.inMemory())
  }

  private func seedAbandonedMidStream(
    _ store: ConversationStore
  ) throws -> (conversation: ConversationID, assistant: MessageID) {
    let conversation = try store.createConversation()
    let user = MessageID.generate()
    let assistant = MessageID.generate()
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: user, role: .user)),
        .messageDelta(MessageDelta(messageID: user, text: "hello")),
        .messageEnd(MessageEnd(messageID: user, stopReason: .natural)),
        .messageStart(MessageStart(messageID: assistant, role: .assistant, model: "test-model")),
        .messageDelta(MessageDelta(messageID: assistant, text: "partial rep")),
      ], to: conversation.id)
    return (conversation.id, assistant)
  }

  @Test("a log abandoned mid-stream is terminated and stops reporting streaming")
  func repairsAbandonedMidStream() throws {
    let store = try makeStore()
    let (conversation, assistant) = try seedAbandonedMidStream(store)

    #expect(try store.transcript(for: conversation).isStreaming)

    try store.repairInterruptedConversations()

    let state = try store.transcript(for: conversation)
    #expect(!state.isStreaming)
    let message = try #require(state.messages.last)
    #expect(message.id == assistant)
    #expect(message.stopReason == .error)
    #expect(message.error != nil)
    #expect(message.text == "partial rep")
    #expect(try store.events(for: conversation).last?.event == .done(Done()))
  }

  @Test("death before the first byte: the empty assistant message gets the error")
  func repairsAbandonedBeforeFirstByte() throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let assistant = MessageID.generate()
    try store.append(
      .messageStart(MessageStart(messageID: assistant, role: .assistant, model: "test-model")),
      to: conversation.id
    )

    try store.repairInterruptedConversations()

    let state = try store.transcript(for: conversation.id)
    #expect(!state.isStreaming)
    let message = try #require(state.messages.last)
    #expect(message.error != nil)
    #expect(message.stopReason == .error)
  }

  @Test("death before the reply started: the turn gets a retryable error")
  func repairsTurnWithNoReply() throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let user = MessageID.generate()
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: user, role: .user)),
        .messageDelta(MessageDelta(messageID: user, text: "hello")),
        .messageEnd(MessageEnd(messageID: user, stopReason: .natural)),
      ], to: conversation.id)

    try store.repairInterruptedConversations()

    let state = try store.transcript(for: conversation.id)
    #expect(!state.isStreaming)
    #expect(state.turnError != nil)
    #expect(try store.events(for: conversation.id).last?.event == .done(Done()))
  }

  @Test("healthy and empty logs are untouched; only broken conversations are repaired")
  func leavesHealthyLogsAlone() throws {
    let store = try makeStore()

    let healthy = try store.createConversation(title: "healthy")
    let message = MessageID.generate()
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: message, role: .assistant)),
        .messageDelta(MessageDelta(messageID: message, text: "done reply")),
        .messageEnd(MessageEnd(messageID: message, stopReason: .natural)),
        .done(Done()),
      ], to: healthy.id)

    let empty = try store.createConversation(title: "empty")
    let (broken, _) = try seedAbandonedMidStream(store)

    try store.repairInterruptedConversations()

    #expect(try store.events(for: healthy.id).count == 4)
    #expect(try store.events(for: empty.id).isEmpty)
    #expect(!(try store.transcript(for: broken).isStreaming))
  }

  @Test("a log ending in an agent boundary is a healthy tail, not a dangling turn")
  func leavesAgentBoundaryTailAlone() throws {
    let store = try makeStore()

    let armed = try store.createConversation(title: "armed-idle")
    try store.append(
      .agentBoundary(
        AgentBoundary(armed: true, harness: "opencode", host: "http://h:1", sessionId: "s1")),
      to: armed.id
    )
    let disarmed = try store.createConversation(title: "disarmed")
    let message = MessageID.generate()
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: message, role: .assistant)),
        .messageEnd(MessageEnd(messageID: message, stopReason: .natural)),
        .done(Done()),
        .agentBoundary(AgentBoundary(armed: false)),
      ], to: disarmed.id)

    try store.repairInterruptedConversations()

    #expect(try store.events(for: armed.id).count == 1)
    #expect(try store.events(for: disarmed.id).count == 4)
    #expect(
      try store.events(for: disarmed.id).last?.event == .agentBoundary(AgentBoundary(armed: false)))
  }

  @Test("repair is idempotent — a second sweep appends nothing")
  func repairIsIdempotent() throws {
    let store = try makeStore()
    let (conversation, _) = try seedAbandonedMidStream(store)

    try store.repairInterruptedConversations()
    let countAfterFirst = try store.events(for: conversation).count
    try store.repairInterruptedConversations()

    #expect(try store.events(for: conversation).count == countAfterFirst)
  }

  @Test("repair stamps the terminal tail at the last activity, not at launch time")
  func repairKeepsLastActivity() throws {
    let store = try makeStore()
    let (conversation, _) = try seedAbandonedMidStream(store)

    let before = try store.events(for: conversation)
    let lastActivity = try #require(before.map(\.timestamp).max())
    let countBefore = before.count

    try store.repairInterruptedConversations()

    let after = try store.events(for: conversation)
    #expect(after.count > countBefore, "repair appended a terminal tail")
    for record in after.dropFirst(countBefore) {
      #expect(
        record.timestamp == lastActivity,
        "a terminal event stamped at launch time would move the conversation off its last activity"
      )
    }
  }

  @Test("repaired seq numbers stay dense")
  func repairKeepsSeqDense() throws {
    let store = try makeStore()
    let (conversation, _) = try seedAbandonedMidStream(store)

    try store.repairInterruptedConversations()

    let seqs = try store.events(for: conversation).map(\.seq)
    #expect(seqs == Array(0..<Int64(seqs.count)))
  }
}
