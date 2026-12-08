import Foundation
import Testing

@testable import WhelkKit

@Suite("The turn state read from the tail")
struct LiveTurnStateTests {
  private func store() throws -> ConversationStore {
    ConversationStore(record: try WhelkRecord.inMemory())
  }

  private let assistant = MessageID("a1")

  private func agree(_ store: ConversationStore, _ id: ConversationID) throws {
    let folded = try store.transcript(for: id)
    let live = try store.liveTurnState(for: id)
    #expect(live.running == folded.isStreaming)
    #expect(live.pendingPermission == folded.pendingPermission)
  }

  @Test("an empty log is idle")
  func emptyLog() throws {
    let store = try store()
    let conversation = try store.createConversation()
    let live = try store.liveTurnState(for: conversation.id)
    #expect(!live.running)
    #expect(!live.needsApproval)
    try agree(store, conversation.id)
  }

  @Test("a turn in flight reads as running")
  func inFlight() throws {
    let store = try store()
    let conversation = try store.createConversation()
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: assistant, role: .assistant)),
        .messageDelta(MessageDelta(messageID: assistant, text: "half a")),
      ], to: conversation.id)
    #expect(try store.liveTurnState(for: conversation.id).running)
    try agree(store, conversation.id)
  }

  @Test("a finished turn reads as idle, however long the history before it")
  func finishedTurn() throws {
    let store = try store()
    let conversation = try store.createConversation()
    for index in 0..<5 {
      let id = MessageID("a\(index)")
      try store.appendBatch(
        [
          .messageStart(MessageStart(messageID: id, role: .assistant)),
          .messageDelta(MessageDelta(messageID: id, text: "reply \(index)")),
          .messageEnd(MessageEnd(messageID: id, stopReason: .natural)),
          .done(Done()),
        ], to: conversation.id)
    }
    #expect(!(try store.liveTurnState(for: conversation.id).running))
    try agree(store, conversation.id)
  }

  @Test("a parked permission is found, and answering it clears the answer")
  func parkedPermission() throws {
    let store = try store()
    let conversation = try store.createConversation()
    let request = PermissionRequest(
      requestID: PermissionRequestID("req-1"),
      toolCallID: ToolCallID("t1"),
      title: "Run a command",
      options: [PermissionOption(id: PermissionOptionID("allow"), label: "Allow", kind: .allow)]
    )
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: assistant, role: .assistant)),
        .permissionRequest(request),
      ], to: conversation.id)
    #expect(try store.liveTurnState(for: conversation.id).needsApproval)
    try agree(store, conversation.id)

    try store.append(.done(Done()), to: conversation.id)
    #expect(!(try store.liveTurnState(for: conversation.id).needsApproval))
    try agree(store, conversation.id)
  }

  @Test("an old parked permission does not leak past the done that ended it")
  func oldPermissionDoesNotLeak() throws {
    let store = try store()
    let conversation = try store.createConversation()
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("a0"), role: .assistant)),
        .permissionRequest(
          PermissionRequest(
            requestID: PermissionRequestID("old"),
            toolCallID: ToolCallID("t0"),
            title: "An old question",
            options: [
              PermissionOption(id: PermissionOptionID("allow"), label: "Allow", kind: .allow)
            ]
          )),
        .done(Done()),
        .messageStart(MessageStart(messageID: assistant, role: .assistant)),
      ], to: conversation.id)
    let live = try store.liveTurnState(for: conversation.id)
    #expect(live.running)
    #expect(!live.needsApproval)
    try agree(store, conversation.id)
  }
}
