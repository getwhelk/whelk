import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Board parity")
struct BoardTests {
  @Test func theCoreFoldsTheCardsAndTheEditsThisClientRecords() {
    let call = ToolCallID(rawValue: "t1")
    let arguments = #"{"card":"steps","kind":"checklist","title":"Steps","items":["Write docs"]}"#
    let events: [SessionEvent] = [
      .toolCallStart(
        ToolCallStart(toolCallID: call, messageID: MessageID(rawValue: "a1"), name: "card_pin")),
      .toolCallUpdate(ToolCallUpdate(toolCallID: call, argumentsFragment: arguments)),
      .toolCallEnd(ToolCallEnd(toolCallID: call, status: .completed)),
      .cardEdit(CardEdit(cardID: "steps", item: 0, value: boardItemValue(done: true))),
    ]
    let records = events.enumerated().map { index, event in
      EventRecord(
        conversationID: ConversationID("c1"), seq: Int64(index), timestamp: Date(), event: event)
    }
    let cards = foldBoard(events: Board.logged(records))
    #expect(cards.map(\.cardId) == ["steps"])
    #expect(cards.first?.items.first?.done == true)
    #expect(boardEditNote(events: Board.logged(records))?.contains("ticked \"Write docs\"") == true)
  }
}
