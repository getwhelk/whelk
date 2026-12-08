import Foundation
import Synchronization
import Testing

@testable import WhelkKit

private final class CommitCounter: Sendable {
  private let count = Mutex(0)

  var commits: Int { count.withLock { $0 } }

  func watch(_ record: WhelkRecord) {
    let (_, wake) = AsyncStream<Void>.makeStream()
    _ = record.changes.watch(
      { _ in
        self.count.withLock { $0 += 1 }
        return false
      }, wake: wake)
  }
}

struct RemoteEventPageTests {
  private func page(_ seqs: ClosedRange<Int64>, device: String = "other") -> [RemoteEvent] {
    seqs.map {
      RemoteEvent(
        conversationID: ConversationID("c1"), device: device, seq: $0,
        timestampMillis: 1_700 + $0, typeTag: "done", payload: #"{"type":"done"}"#, chain: "")
    }
  }

  @Test func aPageOfFiveHundredEventsCommitsOnceWhereOneByOneCommitsFiveHundredTimes() throws {
    let record = try WhelkRecord.inMemory()
    let store = ConversationStore(record: record)
    let counter = CommitCounter()
    counter.watch(record)

    for event in page(1...500) {
      try store.applyRemoteEvents([event])
    }
    #expect(counter.commits == 500)

    #expect(try store.applyRemoteEvents(page(501...1_000)) == 500)
    #expect(counter.commits == 501)
    #expect(try store.applyRemoteEvents(page(501...1_000)) == 0)
    #expect(try store.events(for: ConversationID("c1")).count == 1_000)
  }

  @Test func onlyTheEventsOfThisDeviceAfterTheMarkerArePushed() throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    try store.applyRemoteEvents(page(1...4, device: "mine") + page(3...3))
    let seqs = try store.eventsToPush(for: ConversationID("c1"), device: "mine", after: 2)
      .map(\.seq)
    #expect(seqs == [3, 4])
  }
}
