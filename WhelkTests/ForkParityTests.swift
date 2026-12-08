import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Forking through the core")
struct ForkParityTests {
  private func makeStore() throws -> ConversationStore {
    ConversationStore(record: try WhelkRecord.inMemory(), projector: RustProjector())
  }

  private func turn(_ id: String, role: Role = .assistant, text: String) -> [SessionEvent] {
    let messageID = MessageID(id)
    return [
      .messageStart(MessageStart(messageID: messageID, role: role)),
      .messageDelta(MessageDelta(messageID: messageID, text: text)),
      .messageEnd(MessageEnd(messageID: messageID, stopReason: .natural)),
    ]
  }

  @Test("forking copies the parent's log up to the chosen turn and no further")
  func forkCopiesThePrefix() throws {
    let store = try makeStore()
    let parent = try store.createConversation(title: "Original")
    var samples = turn("u1", role: .user, text: "first question")
    samples += turn("a1", text: "first answer")
    samples += [.done(Done())]
    samples += turn("u2", role: .user, text: "second question")
    samples += [.done(Done())]
    try store.appendBatch(samples, to: parent.id)

    let fork = try #require(try store.forkConversation(parent.id, afterMessage: MessageID("a1")))
    let forked = try store.events(for: fork.id).map(\.event)

    #expect(forked.dropLast() == Array(samples.prefix(6)))
    #expect(forked.last == .done(Done()))

    #expect(try store.events(for: parent.id).map(\.event) == samples)

    #expect(try store.events(for: fork.id).map(\.seq) == [0, 1, 2, 3, 4, 5, 6])
  }

  @Test("a fork opens at rest, not stuck streaming")
  func forkTerminatesItsLog() throws {
    let store = try makeStore()
    let parent = try store.createConversation(title: "Original")
    let message = MessageID("m1")
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: message, role: .assistant)),
        .messageEnd(MessageEnd(messageID: message, stopReason: .natural)),
        .done(Done()),
      ], to: parent.id)

    let fork = try #require(try store.forkConversation(parent.id, afterMessage: message))

    #expect(try store.transcript(for: fork.id).isStreaming == false)
    if case .done = try #require(try store.events(for: fork.id).last?.event) {
    } else {
      Issue.record("a forked log must end at a resting tail")
    }
  }

  @Test("a fork inherits the parent's settings but never its agent session")
  func forkInheritsSettingsNotArming() throws {
    let store = try makeStore()
    var parent = try store.createConversation(title: "Armed work")
    parent.serverId = ServerID("srv-1")
    parent.modelId = "qwen-coder"
    parent.systemPrompt = "Be terse."
    parent.agentHarness = .opencode
    parent.agentHost = "http://gpu-box:41234"
    parent.agentSessionId = "sess_123"
    try store.updateConversation(parent)
    let message = MessageID("m1")
    try store.appendBatch(turn(message.rawValue, text: "hi"), to: parent.id)

    let fork = try #require(try store.forkConversation(parent.id, afterMessage: message))
    #expect(fork.serverId == ServerID("srv-1"))
    #expect(fork.modelId == "qwen-coder")
    #expect(fork.systemPrompt == "Be terse.")
    #expect(fork.agentSessionId == nil)
    #expect(fork.pinned == false)
  }

  @Test("a turn still streaming is refused as unfinished, not as a broken record")
  func forkOfAnUnfinishedTurn() throws {
    let store = try makeStore()
    let parent = try store.createConversation(title: "Mid-turn")
    let message = MessageID("a1")
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: message, role: .assistant)),
        .messageDelta(MessageDelta(messageID: message, text: "partial")),
      ], to: parent.id)

    #expect(throws: ForkRefused.self) {
      _ = try store.forkConversation(parent.id, afterMessage: message)
    }
  }

  @Test("forking an unknown conversation returns nil rather than claiming the turn is unfinished")
  func forkOfUnknownParent() throws {
    let store = try makeStore()
    #expect(
      try store.forkConversation(ConversationID("nope"), afterMessage: MessageID("m1")) == nil)
  }
}

extension ForkParityTests {
  @Test("a fork does not carry the parent's preset connector ids")
  func forkDropsPresetIntent() throws {
    let store = try makeStore()
    let parent = try store.createConversation(
      title: "From a preset",
      presetConnectorIDs: ["local_files"]
    )
    try store.appendBatch(
      turn("a1", text: "hello") + [.done(Done())],
      to: parent.id
    )

    let fork = try #require(try store.forkConversation(parent.id, afterMessage: MessageID("a1")))

    #expect(try store.conversation(id: fork.id)?.presetConnectorIDs == [])
    #expect(try store.conversation(id: parent.id)?.presetConnectorIDs == ["local_files"])
  }
}
