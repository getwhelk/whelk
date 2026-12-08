import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Document artifact parity")
struct DocumentShelfTests {
  private let arguments = ##"{"document":"plan","title":"Plan","markdown":"# One"}"##

  @Test func theCoreFoldsTheRevisionsThisClientRecords() {
    let call = ToolCallID(rawValue: "t1")
    let events: [SessionEvent] = [
      .toolCallStart(
        ToolCallStart(
          toolCallID: call, messageID: MessageID(rawValue: "a1"), name: "document_write")),
      .toolCallUpdate(ToolCallUpdate(toolCallID: call, argumentsFragment: arguments)),
      .toolCallEnd(ToolCallEnd(toolCallID: call, status: .completed)),
    ]
    let records = events.enumerated().map { index, event in
      EventRecord(
        conversationID: ConversationID("c1"), seq: Int64(index), timestamp: Date(), event: event)
    }
    let documents = DocumentShelf.documents(in: records)
    #expect(documents.map(\.documentId) == ["plan"])
    #expect(documents.first?.revisions.first?.markdown == "# One")
  }

  @Test func aCompletedWriteShowsItsCardUnderTheReply() {
    let message = TranscriptMessage(
      id: MessageID(rawValue: "a1"), role: .assistant,
      segments: [
        .toolCall(
          .init(
            id: ToolCallID(rawValue: "t1"), name: "document_write", arguments: arguments,
            status: .completed)),
        .toolCall(.init(id: ToolCallID(rawValue: "t2"), name: "document_write", status: .failed)),
      ])
    #expect(DocumentShelf.cards(in: message).map(\.call.title) == ["Plan"])
  }
}
