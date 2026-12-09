import Foundation
import Testing

@testable import WhelkKit

@Suite("Conversation observation")
struct ConversationObservationTests {
  @Test("an open conversation sees its new title without a reload")
  func aNewTitleReachesAnExistingObserver() async throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation(title: "New Conversation")
    let observation = store.observeConversation(id: conversation.id)
    let (stream, continuation) = AsyncStream<ConversationRecord?>.makeStream()
    let observer = Task {
      do {
        for try await record in observation {
          continuation.yield(record)
        }
      } catch {
      }
      continuation.finish()
    }
    let deadline = Task {
      try? await Task.sleep(for: .seconds(30))
      observer.cancel()
      continuation.finish()
    }
    defer {
      deadline.cancel()
      observer.cancel()
    }

    var records = stream.makeAsyncIterator()
    let initial = await records.next()
    #expect(initial??.title == "New Conversation")

    try store.setTitle("What does Whelk keep on my device?", id: conversation.id)

    var seen: String?
    while let record = await records.next() {
      seen = record?.title
      if seen == "What does Whelk keep on my device?" { break }
    }
    #expect(seen == "What does Whelk keep on my device?")
  }

  @Test("the list loads once for a message, not once for each streamed delta")
  func streamedDeltasDoNotReloadTheList() async throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation(title: "New Conversation")
    let (stream, continuation) = AsyncStream<[ConversationRecord]>.makeStream()
    let observer = Task {
      for try await list in store.observeConversations() {
        continuation.yield(list)
      }
    }
    defer { observer.cancel() }
    var lists = stream.makeAsyncIterator()
    _ = await lists.next()

    let message = MessageID("a1")
    try store.append(
      .messageStart(MessageStart(messageID: message, role: .assistant)), to: conversation.id)
    for index in 0..<40 {
      try store.append(
        .messageDelta(MessageDelta(messageID: message, text: "tok \(index) ")), to: conversation.id)
    }
    for cursor in 1...40 {
      try store.appendFromAgent(
        [.toolCallOutput(ToolCallOutput(toolCallID: ToolCallID("t1"), text: "line\n"))],
        to: conversation.id, cursor: cursor)
    }
    try store.append(
      .messageEnd(MessageEnd(messageID: message, stopReason: .natural)), to: conversation.id)
    try store.setTitle("Done", id: conversation.id)

    var loads = 0
    while let list = await lists.next() {
      loads += 1
      if list.first?.title == "Done" { break }
    }
    #expect(loads <= 3)
  }

  @Test("an open conversation does not see the same row again for each streamed delta")
  func streamedDeltasDoNotRepeatTheRow() async throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation(title: "New Conversation")
    let (stream, continuation) = AsyncStream<ConversationRecord?>.makeStream()
    let observer = Task {
      for try await record in store.observeConversation(id: conversation.id) {
        continuation.yield(record)
      }
    }
    defer { observer.cancel() }
    var records = stream.makeAsyncIterator()
    #expect(await records.next()??.title == "New Conversation")

    let message = MessageID("a1")
    try store.append(
      .messageStart(MessageStart(messageID: message, role: .assistant)), to: conversation.id)
    let started = try store.conversation(id: conversation.id)
    for index in 0..<40 {
      try store.append(
        .messageDelta(MessageDelta(messageID: message, text: "tok \(index) ")), to: conversation.id)
    }
    try store.setTitle("Done", id: conversation.id)

    var seen: [String] = []
    while let record = await records.next() {
      seen.append(record?.title ?? "")
      if record?.title == "Done" { break }
    }
    #expect(seen.last == "Done")
    #expect(seen.count <= 2, "the row came back \(seen.count) times: \(seen)")
    #expect(started?.title == "New Conversation")
  }

  @Test("a streamed delta leaves the activity time of the conversation alone")
  func aStreamedDeltaLeavesUpdatedAtAlone() async throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation(title: "New Conversation")
    let message = MessageID("a1")
    try store.append(
      .messageStart(MessageStart(messageID: message, role: .assistant)), to: conversation.id)
    let started = try #require(try store.conversation(id: conversation.id)).updatedAt

    try await Task.sleep(for: .milliseconds(20))
    try store.append(
      .messageDelta(MessageDelta(messageID: message, text: "tok ")), to: conversation.id)
    try store.appendFromAgent(
      [.toolCallOutput(ToolCallOutput(toolCallID: ToolCallID("t1"), text: "line\n"))],
      to: conversation.id, cursor: 1)
    #expect(try store.conversation(id: conversation.id)?.updatedAt == started)

    try await Task.sleep(for: .milliseconds(20))
    try store.append(
      .messageEnd(MessageEnd(messageID: message, stopReason: .natural)), to: conversation.id)
    #expect(try #require(try store.conversation(id: conversation.id)).updatedAt > started)
  }
}
