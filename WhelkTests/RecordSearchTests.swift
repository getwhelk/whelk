import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Searching the record")
struct RecordSearchTests {
  private func makeStore() throws -> ConversationStore {
    ConversationStore(record: try WhelkRecord.inMemory(), projector: RustProjector())
  }

  private func turn(_ id: String, role: Role, text: String) -> [SessionEvent] {
    let messageID = MessageID(id)
    return [
      .messageStart(MessageStart(messageID: messageID, role: role)),
      .messageDelta(MessageDelta(messageID: messageID, text: text)),
      .messageEnd(MessageEnd(messageID: messageID, stopReason: .natural)),
    ]
  }

  @Test("a word inside a message is found, with the conversation it is in")
  func findsAMessage() throws {
    let store = try makeStore()
    let conversation = try store.createConversation(title: "Molluscs")
    try store.appendBatch(
      turn("a1", role: .assistant, text: "a whelk is a predatory sea snail"),
      to: conversation.id
    )

    let results = try RecordSearch.search(query: "snail", in: store)

    #expect(results.hits.count == 1)
    #expect(results.hits[0].conversationID == conversation.id)
    #expect(results.hits[0].conversationTitle == "Molluscs")
    #expect(results.hits[0].role == "assistant")
    #expect(results.hits[0].snippet.contains("snail"))
    #expect(results.truncated == false)
  }

  @Test("what the model said is found, not only what the person typed")
  func findsBothSpeakers() throws {
    let store = try makeStore()
    let conversation = try store.createConversation(title: "Molluscs")
    try store.appendBatch(
      turn("u1", role: .user, text: "where does a whelk live")
        + turn("a1", role: .assistant, text: "a whelk lives on the sea floor"),
      to: conversation.id
    )

    let roles = try RecordSearch.search(query: "whelk", in: store).hits.map(\.role)

    #expect(roles == ["user", "assistant"])
  }

  @Test("a title that matches is not a message that matches")
  func titlesAreNotSearchedHere() throws {
    let store = try makeStore()
    let conversation = try store.createConversation(title: "Whelks")
    try store.appendBatch(
      turn("a1", role: .assistant, text: "nothing relevant here"),
      to: conversation.id
    )

    #expect(try RecordSearch.search(query: "whelk", in: store).hits.isEmpty)
  }

  @Test("a query under the floor matches nothing, even when it is there")
  func shortQueriesDoNotFold() throws {
    let store = try makeStore()
    let conversation = try store.createConversation(title: "Molluscs")
    try store.appendBatch(
      turn("a1", role: .assistant, text: "in the sea"),
      to: conversation.id
    )

    #expect(try RecordSearch.search(query: "in", in: store).hits.isEmpty)
    #expect(RecordSearch.minimumQueryCharacters == 3)
  }

  @Test("an empty record answers with nothing rather than failing")
  func anEmptyRecordIsAnAnswer() throws {
    #expect(try RecordSearch.search(query: "whelk", in: try makeStore()).hits.isEmpty)
  }

  @Test("reasoning is not searched, because it is not on the screen")
  func reasoningIsNotProse() throws {
    let store = try makeStore()
    let conversation = try store.createConversation(title: "Molluscs")
    let messageID = MessageID("a1")
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: messageID, role: .assistant)),
        .messageDelta(MessageDelta(messageID: messageID, channel: .reasoning, text: "gastropod")),
        .messageDelta(MessageDelta(messageID: messageID, text: "it is a sea snail")),
        .messageEnd(MessageEnd(messageID: messageID, stopReason: .natural)),
      ],
      to: conversation.id
    )

    #expect(try RecordSearch.search(query: "gastropod", in: store).hits.isEmpty)
    #expect(try RecordSearch.search(query: "snail", in: store).hits.count == 1)
  }

  @Test("case folds the core's way rather than Foundation's")
  func caseFoldsOnce() throws {
    let store = try makeStore()
    let conversation = try store.createConversation(title: "Places")
    try store.appendBatch(
      turn("a1", role: .assistant, text: "İstanbul"),
      to: conversation.id
    )

    #expect(try RecordSearch.search(query: "istanbul", in: store).hits.isEmpty)
  }

  @Test("a hit carries a stable id, so several from one conversation are distinct")
  func hitsAreIdentifiable() throws {
    let store = try makeStore()
    let conversation = try store.createConversation(title: "Molluscs")
    try store.appendBatch(
      turn("u1", role: .user, text: "whelk one")
        + turn("a1", role: .assistant, text: "whelk two"),
      to: conversation.id
    )

    let ids = try RecordSearch.search(query: "whelk", in: store).hits.map(\.id)

    #expect(ids.count == 2)
    #expect(Set(ids).count == 2)
  }
}
