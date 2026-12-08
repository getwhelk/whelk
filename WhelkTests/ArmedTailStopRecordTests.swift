import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("A stopped armed tail records a person-facing event")
struct ArmedTailStopRecordTests {
  private let reasons: [(TailStopReason, String)] = [
    (.hubUnreachable, "hub_unreachable"),
    (.writesFailing, "writes_failing"),
    (.undecodableFrame, "undecodable_frame"),
  ]

  @Test("each stop reason builds an error the record keeps and the person reads")
  func eachReasonBuildsAReattachOffer() throws {
    let decoder = JSONDecoder()
    var messages: Set<String> = []
    for (reason, wire) in reasons {
      let json = tailStoppedEventJson(reason: reason)
      let event = try decoder.decode(SessionEvent.self, from: Data(json.utf8))
      guard case .error(let error) = event else {
        Issue.record("\(reason): a stopped tail leaves an error, not a silent return")
        continue
      }
      #expect(error.messageKey == .armedTailStopped)
      #expect(error.messageArgs?["reason"] == wire)
      #expect(!error.displayMessage.isEmpty)
      messages.insert(error.displayMessage)
    }
    #expect(messages.contains { $0.contains("Open it again") })
    #expect(messages.count == 3)
  }

  @Test("the stop record survives a round trip through the store")
  func theStopRecordIsPersisted() throws {
    let store = ConversationStore(
      record: try WhelkRecord.inMemory(), projector: RustProjector())
    let conversation = try store.createConversation(title: "Armed").id
    let json = tailStoppedEventJson(reason: .undecodableFrame)
    let event = try JSONDecoder().decode(SessionEvent.self, from: Data(json.utf8))
    _ = try store.appendFromAgent([event], to: conversation, cursor: nil)

    let recorded = try store.events(for: conversation)
    #expect(recorded.count == 1)
    guard case .error(let error) = recorded.first?.event else {
      Issue.record("the stop was not recorded as an error the person can read")
      return
    }
    #expect(error.messageKey == .armedTailStopped)
    #expect(error.messageArgs?["reason"] == "undecodable_frame")
  }
}
