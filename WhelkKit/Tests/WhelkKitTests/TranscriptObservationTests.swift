import Foundation
import Testing

@testable import WhelkKit

@Suite("Transcript observation")
struct TranscriptObservationTests {

  private struct Delivery {
    var initial: TranscriptState?
    var afterChange: TranscriptState?
  }

  private static func deliver(
    store: ConversationStore,
    conversationID: ConversationID,
    change: () throws -> Void,
    matching: (TranscriptState) -> Bool
  ) async throws -> Delivery {
    let observation = store.liveTranscript(for: conversationID).updates()
    let (stream, continuation) = AsyncStream<TranscriptState>.makeStream()
    let observer = Task {
      do {
        for try await state in observation {
          continuation.yield(state)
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
      continuation.finish()
    }

    var states = stream.makeAsyncIterator()
    guard let initial = await states.next() else { return Delivery() }
    try change()
    while let state = await states.next() {
      if matching(state) { return Delivery(initial: initial, afterChange: state) }
    }
    return Delivery(initial: initial)
  }

  @Test("the first event in an empty conversation reaches an existing observer")
  func firstEventReachesAnEarlierObserver() async throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation()

    let delivered = try await Self.deliver(
      store: store,
      conversationID: conversation.id,
      change: {
        _ = try store.append(
          .messageStart(MessageStart(messageID: MessageID("m-hello"), role: .user)),
          to: conversation.id)
      },
      matching: { !$0.messages.isEmpty }
    )

    #expect(
      delivered.initial?.messages.isEmpty == true,
      "the observation must register on the empty conversation, before the write"
    )
    #expect(try store.transcript(for: conversation.id).messages.isEmpty == false)
    #expect(
      delivered.afterChange?.messages.isEmpty == false,
      "an observer that started before the first write must still hear about it"
    )
  }

  @Test("an append reaches an observer of a conversation that already has events")
  func appendReachesObserverOfNonEmptyConversation() async throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation()
    _ = try store.append(
      .messageStart(MessageStart(messageID: MessageID("m-first"), role: .user)),
      to: conversation.id)
    let before = try store.transcript(for: conversation.id).messages.count

    let delivered = try await Self.deliver(
      store: store,
      conversationID: conversation.id,
      change: {
        _ = try store.append(
          .messageStart(MessageStart(messageID: MessageID("m-second"), role: .user)),
          to: conversation.id)
      },
      matching: { $0.messages.count > before }
    )

    #expect(
      delivered.initial?.messages.count == before,
      "the observation must register on what the log already held, before the write"
    )
    #expect((delivered.afterChange?.messages.count ?? 0) > before)
  }
}
